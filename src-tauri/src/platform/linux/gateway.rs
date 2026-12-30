//! The way to the internet for a server in the sandbox.
//!
//! Its box has a network of its own with nothing on it, so nothing in there can
//! connect anywhere. When the person allows the internet, the app listens on
//! one port inside that network and answers as an HTTP proxy. It looks a name
//! up itself, refuses this computer and the local network, and connects to
//! exactly the addresses it checked. If any of this fails the box has no
//! network, never an open one. While the app is offline it refuses everything.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use url::{Host, Url};

use crate::network::{NetReason, NetworkGate};

const PORT: u16 = 3128;
const MAX_HEAD: usize = 32 * 1024;
const MAX_OPEN: usize = 100;
const WAIT: Duration = Duration::from_secs(15);

type Blocked = fn(IpAddr) -> Option<&'static str>;
/// The gate that is asked before each connection, and what the badge says of it.
type Network = (Arc<NetworkGate>, NetReason);
type Note = Box<dyn Fn(String) + Send + Sync>;

/// What tells a program in the box to use the gateway. Its own loopback it reaches itself.
pub fn proxy_env() -> Vec<(String, String)> {
    let proxy = format!("http://127.0.0.1:{PORT}");
    let mut env: Vec<(String, String)> = ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"].iter().map(|name| (name.to_string(), proxy.clone())).collect();
    env.extend(["NO_PROXY", "no_proxy"].iter().map(|name| (name.to_string(), "localhost,127.0.0.1,::1".to_string())));
    // Node's own fetch looks at the variables above only when this is set.
    env.push(("NODE_USE_ENV_PROXY".into(), "1".into()));
    env
}

// ------------------------------------------------- opening it

/// A box that waits, before it starts its program, for the gateway to be there.
pub struct Opening {
    info: io::PipeReader,
    go: io::PipeWriter,
}

impl Opening {
    /// The arguments for bubblewrap: where to say which process the box is, and
    /// what to wait for.
    pub fn new(cmd: &mut Command) -> io::Result<(Self, [String; 4])> {
        let (info, tell) = io::pipe()?;
        let (wait, go) = io::pipe()?;
        let args = ["--info-fd".into(), tell.as_raw_fd().to_string(), "--block-fd".into(), wait.as_raw_fd().to_string()];
        // SAFETY: fcntl alone, which may be called between fork and exec. These
        // two stay open in bubblewrap, and in no other program started meanwhile.
        unsafe {
            cmd.pre_exec(move || {
                for fd in [tell.as_raw_fd(), wait.as_raw_fd()] {
                    if libc::fcntl(fd, libc::F_SETFD, 0) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        Ok((Self { info, go }, args))
    }

    /// Open the gateway in the box that was started, and let its program begin.
    /// The command must be gone by now: it holds the other ends of the pipes.
    pub fn open(mut self, network: Network, note: impl Fn(String) + Send + Sync + 'static) -> Result<Gateway, String> {
        let mut info = String::new();
        self.info.read_to_string(&mut info).map_err(|e| e.to_string())?;
        let pid = serde_json::from_str::<serde_json::Value>(&info).ok().and_then(|info| info["child-pid"].as_i64()).ok_or("the sandbox did not start")?;
        let listener = listen_in(pid).map_err(|e| e.to_string())?;
        let gateway = Gateway::serve(listener, crate::web::refused_address, network, Box::new(note)).map_err(|e| e.to_string())?;
        self.go.write_all(b"1").map_err(|e| e.to_string())?;
        Ok(gateway)
    }
}

/// A socket that listens on the loopback of the box that process `pid` is in.
/// A socket belongs for good to the network it was made in, so a short-lived
/// child goes in there, makes it, and hands it back.
fn listen_in(pid: i64) -> io::Result<TcpListener> {
    const NS_GET_USERNS: libc::Ioctl = 0xb701;
    let net = File::open(format!("/proc/{pid}/ns/net"))?;
    // SAFETY: asks for the user namespace that owns `net`; the answer is a new descriptor.
    let user = unsafe { libc::ioctl(net.as_raw_fd(), NS_GET_USERNS) };
    if user < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: just made, and nobody else's.
    let user = unsafe { OwnedFd::from_raw_fd(user) };
    let (ours, theirs) = UnixStream::pair()?;

    // SAFETY: the child only makes system calls, on memory made before the
    // fork, and leaves with _exit. The app has other threads, so it may do no more.
    let child = unsafe { libc::fork() };
    if child == 0 {
        // SAFETY: as above.
        unsafe { libc::_exit(make_and_send(user.as_raw_fd(), net.as_raw_fd(), theirs.as_raw_fd())) }
    }
    if child < 0 {
        return Err(io::Error::last_os_error());
    }
    drop(theirs);
    let got = receive(ours.as_raw_fd());
    let mut status = 0;
    // SAFETY: waits for the child made above.
    while unsafe { libc::waitpid(child, &mut status, 0) } < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {}
    match got {
        Some(socket) => Ok(TcpListener::from(socket)),
        None => Err(io::Error::from_raw_os_error(libc::WEXITSTATUS(status))),
    }
}

/// Room for one descriptor beside a message, aligned as its header must be.
#[repr(C)]
union Beside {
    _align: libc::cmsghdr,
    room: [u8; 64],
}

/// Runs `with` on a message of one byte with room for a descriptor beside it.
///
/// # Safety
/// `with` may use the message only while it runs.
unsafe fn message<T>(with: impl FnOnce(&mut libc::msghdr) -> T) -> T {
    let mut byte = 1u8;
    let mut part = libc::iovec { iov_base: (&raw mut byte).cast(), iov_len: 1 };
    let mut beside = Beside { room: [0; 64] };
    let mut message: libc::msghdr = std::mem::zeroed();
    message.msg_iov = &raw mut part;
    message.msg_iovlen = 1;
    message.msg_control = (&raw mut beside).cast();
    message.msg_controllen = libc::CMSG_SPACE(size_of::<RawFd>() as u32) as _;
    with(&mut message)
}

/// In the child: enter the box's network, listen, and send the socket. What
/// comes back is 0 or the system's error, as the child's exit code.
unsafe fn make_and_send(user: RawFd, net: RawFd, to: RawFd) -> i32 {
    let failed = || io::Error::last_os_error().raw_os_error().unwrap_or(libc::EIO);
    if libc::setns(user, libc::CLONE_NEWUSER) != 0 || libc::setns(net, libc::CLONE_NEWNET) != 0 {
        return failed();
    }
    let socket = libc::socket(libc::AF_INET, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
    let mut at: libc::sockaddr_in = std::mem::zeroed();
    at.sin_family = libc::AF_INET as _;
    at.sin_port = PORT.to_be();
    at.sin_addr.s_addr = u32::from_ne_bytes([127, 0, 0, 1]);
    if socket < 0 || libc::bind(socket, (&raw const at).cast(), size_of::<libc::sockaddr_in>() as _) != 0 || libc::listen(socket, 64) != 0 {
        return failed();
    }
    let sent = message(|message| {
        let head = libc::CMSG_FIRSTHDR(message);
        (*head).cmsg_level = libc::SOL_SOCKET;
        (*head).cmsg_type = libc::SCM_RIGHTS;
        (*head).cmsg_len = libc::CMSG_LEN(size_of::<RawFd>() as u32) as _;
        libc::CMSG_DATA(head).cast::<RawFd>().write_unaligned(socket);
        libc::sendmsg(to, message, 0)
    });
    if sent == 1 { 0 } else { failed() }
}

fn receive(from: RawFd) -> Option<OwnedFd> {
    // SAFETY: the kernel fills the message, and a descriptor in it is new and ours.
    unsafe {
        message(|message| {
            if libc::recvmsg(from, message, libc::MSG_CMSG_CLOEXEC) != 1 {
                return None;
            }
            let head = libc::CMSG_FIRSTHDR(message).as_ref()?;
            (head.cmsg_type == libc::SCM_RIGHTS).then(|| OwnedFd::from_raw_fd(libc::CMSG_DATA(head).cast::<RawFd>().read_unaligned()))
        })
    }
}

// ------------------------------------------------- what it lets through

/// Open while it is kept. Dropping it ends every connection through it.
pub struct Gateway {
    shared: Arc<Shared>,
    listener: TcpListener,
}

struct Shared {
    blocked: Blocked,
    network: Network,
    note: Note,
    closed: AtomicBool,
    open: Mutex<HashMap<usize, Vec<TcpStream>>>,
}

impl Gateway {
    fn serve(listener: TcpListener, blocked: Blocked, network: Network, note: Note) -> io::Result<Self> {
        let shared = Arc::new(Shared { blocked, network, note, closed: AtomicBool::new(false), open: Mutex::default() });
        let (accepting, serving) = (listener.try_clone()?, shared.clone());
        thread::Builder::new().name("mcp-gateway".into()).spawn(move || {
            for id in 0.. {
                let client = accepting.accept();
                if serving.closed.load(Ordering::SeqCst) {
                    return;
                }
                let Ok((client, _)) = client else {
                    // Out of descriptors, say. It passes.
                    thread::sleep(Duration::from_millis(50));
                    continue;
                };
                let shared = serving.clone();
                let _ = thread::Builder::new().name("mcp-connection".into()).spawn(move || {
                    if shared.keep(id, &client) {
                        let _ = shared.answer(id, client);
                    }
                    shared.open.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                });
            }
        })?;
        Ok(Self { shared, listener })
    }

    /// End every connection through it. The next one is asked about anew.
    pub fn cut(&self) {
        for stream in self.shared.open.lock().unwrap_or_else(|e| e.into_inner()).values().flatten() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::SeqCst);
        // SAFETY: a socket of ours. This wakes the thread that waits on it.
        unsafe { libc::shutdown(self.listener.as_raw_fd(), libc::SHUT_RDWR) };
        self.cut();
    }
}

impl Shared {
    /// List a connection, so that closing the gateway ends it. False when it is closed or full.
    fn keep(&self, id: usize, stream: &TcpStream) -> bool {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        if self.closed.load(Ordering::SeqCst) || (open.len() >= MAX_OPEN && !open.contains_key(&id)) {
            return false;
        }
        let Ok(copy) = stream.try_clone() else { return false };
        open.entry(id).or_default().push(copy);
        true
    }

    fn answer(&self, id: usize, mut client: TcpStream) -> io::Result<()> {
        client.set_read_timeout(Some(WAIT))?;
        let Some((head, rest)) = read_head(&mut client)? else { return refuse(&mut client, "400 Bad Request", "That is not a request for a proxy.") };
        let Some(request) = Request::parse(&head) else { return refuse(&mut client, "400 Bad Request", "That is not a request for a proxy.") };
        // In the badge for as long as the connection lasts.
        let Ok(_shown) = self.network.0.hold(self.network.1) else {
            let why = format!("{} was not reached, because Lowerbeam is offline.", request.host);
            (self.note)(format!("Lowerbeam: {why}"));
            return refuse(&mut client, "503 Service Unavailable", &why);
        };
        let mut site = match self.connect(&request.host, request.port) {
            Ok(site) => site,
            Err((status, why)) => {
                (self.note)(format!("Lowerbeam: {why}"));
                return refuse(&mut client, status, &why);
            }
        };
        // Offline is marked first and what is listed is cut second, so one of
        // the two finds a connection made at that moment.
        if !self.keep(id, &site) || self.network.0.is_offline() {
            return Ok(());
        }
        match &request.forward {
            Some(head) => site.write_all(head.as_bytes())?,
            None => client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")?,
        }
        site.write_all(&rest)?;
        client.set_read_timeout(None)?;

        let (mut from_client, mut to_site) = (client.try_clone()?, site.try_clone()?);
        let up = thread::Builder::new().name("mcp-connection".into()).spawn(move || {
            let _ = io::copy(&mut from_client, &mut to_site);
            let _ = to_site.shutdown(Shutdown::Write);
        })?;
        let _ = io::copy(&mut site, &mut client);
        // The site is done, or gone: a client that keeps its side open is not waited for.
        let _ = client.shutdown(Shutdown::Both);
        let _ = site.shutdown(Shutdown::Both);
        let _ = up.join();
        Ok(())
    }

    /// Every address of the host is checked, and only those are connected to:
    /// asking again could give another answer.
    fn connect(&self, host: &Host<String>, port: u16) -> Result<TcpStream, (&'static str, String)> {
        let addrs: Vec<SocketAddr> = match host {
            Host::Ipv4(ip) => vec![(*ip, port).into()],
            Host::Ipv6(ip) => vec![(*ip, port).into()],
            Host::Domain(name) => (name.as_str(), port).to_socket_addrs().map(Iterator::collect).unwrap_or_default(),
        };
        if addrs.is_empty() {
            return Err(("502 Bad Gateway", format!("{host} could not be looked up.")));
        }
        if let Some(why) = addrs.iter().find_map(|addr| (self.blocked)(addr.ip())) {
            return Err(("403 Forbidden", format!("{host}:{port} was refused, because it is {why}. A server in the sandbox reaches only the internet.")));
        }
        let mut last = None;
        for addr in &addrs {
            match TcpStream::connect_timeout(addr, WAIT) {
                Ok(site) => return Ok(site),
                Err(e) => last = Some(e),
            }
        }
        Err(("502 Bad Gateway", format!("{host}:{port} could not be reached: {}.", last.map(|e| e.to_string()).unwrap_or_default())))
    }
}

fn refuse(client: &mut TcpStream, status: &str, why: &str) -> io::Result<()> {
    write!(client, "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{why}", why.len())?;
    client.shutdown(Shutdown::Write)
}

/// The request's head, and what came after it. None when there is no end to it.
fn read_head(client: &mut TcpStream) -> io::Result<Option<(String, Vec<u8>)>> {
    let mut got = Vec::new();
    let mut part = [0u8; 4096];
    loop {
        if let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            let rest = got.split_off(end + 4);
            return Ok(String::from_utf8(got).ok().map(|head| (head, rest)));
        }
        let n = client.read(&mut part)?;
        if n == 0 || got.len() > MAX_HEAD {
            return Ok(None);
        }
        got.extend_from_slice(&part[..n]);
    }
}

struct Request {
    host: Host<String>,
    port: u16,
    /// The head to send on, or None for a tunnel.
    forward: Option<String>,
}

impl Request {
    fn parse(head: &str) -> Option<Self> {
        let (first, headers) = head.trim_end().split_once("\r\n").unwrap_or((head.trim_end(), ""));
        let [method, target, version] = first.split(' ').collect::<Vec<_>>().try_into().ok()?;
        if method == "CONNECT" {
            // As an address, so that every way to write an IP is read as one.
            let url = Url::parse(&format!("http://{target}")).ok()?;
            return Some(Self { host: url.host()?.to_owned(), port: url.port_or_known_default()?, forward: None });
        }
        let url = Url::parse(target).ok().filter(|url| url.scheme() == "http")?;
        let path = &url[url::Position::BeforePath..url::Position::AfterQuery];
        let mut forward = format!("{method} {path} {version}\r\n");
        for line in headers.split("\r\n").filter(|line| !line.is_empty()) {
            let name = line.split(':').next().unwrap_or_default().trim().to_ascii_lowercase();
            if !["connection", "proxy-connection", "proxy-authorization", "keep-alive"].contains(&name.as_str()) {
                forward.push_str(line);
                forward.push_str("\r\n");
            }
        }
        // One request each: the next can be for another site, and is checked again.
        forward.push_str("Connection: close\r\n\r\n");
        Some(Self { host: url.host()?.to_owned(), port: url.port_or_known_default()?, forward: Some(forward) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A site on this computer that answers one request with what it was sent.
    fn site() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for mut client in listener.incoming().flatten() {
                let (head, _) = read_head(&mut client).unwrap().unwrap();
                let _ = write!(client, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{head}");
            }
        });
        port
    }

    fn gateway(blocked: Blocked) -> (Gateway, SocketAddr, Arc<Mutex<Vec<String>>>) {
        gateway_on(blocked, Arc::new(NetworkGate::new(false)))
    }

    fn gateway_on(blocked: Blocked, network: Arc<NetworkGate>) -> (Gateway, SocketAddr, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let notes = Arc::new(Mutex::new(Vec::new()));
        let kept = notes.clone();
        (Gateway::serve(listener, blocked, (network, NetReason::McpServer), Box::new(move |note| kept.lock().unwrap().push(note))).unwrap(), at, notes)
    }

    fn ask(at: SocketAddr, request: &str) -> String {
        let mut client = TcpStream::connect(at).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        client.write_all(request.as_bytes()).unwrap();
        let mut said = String::new();
        let _ = client.read_to_string(&mut said);
        said
    }

    #[test]
    fn a_request_is_passed_on_and_a_tunnel_is_opened() {
        let port = site();
        let (_gateway, at, _) = gateway(|_| None);
        let said = ask(at, &format!("GET http://127.0.0.1:{port}/a?b=c HTTP/1.1\r\nHost: x\r\nProxy-Authorization: secret\r\nConnection: keep-alive\r\n\r\n"));
        assert!(said.contains("GET /a?b=c HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"), "{said}");
        assert!(!said.contains("secret"));

        let said = ask(at, &format!("CONNECT 127.0.0.1:{port} HTTP/1.1\r\n\r\nGET /through HTTP/1.1\r\n\r\n"));
        assert!(said.starts_with("HTTP/1.1 200 Connection established\r\n\r\n"), "{said}");
        assert!(said.contains("GET /through"), "{said}");
        assert!(ask(at, "hello\r\n\r\n").starts_with("HTTP/1.1 400"));
        assert!(ask(at, "GET ftp://example.com/ HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 400"));
    }

    #[test]
    fn this_computer_and_the_local_network_are_refused_however_they_are_written() {
        let port = site();
        let (_gateway, at, notes) = gateway(crate::web::refused_address);
        for host in ["127.0.0.1", "localhost", "127.1", "2130706433", "0x7f000001", "0.0.0.0", "[::1]", "[::ffff:127.0.0.1]", "[::]", "192.168.1.1", "10.0.0.1", "169.254.169.254", "[fe80::1]", "[fd00::1]"] {
            for request in [format!("CONNECT {host}:{port} HTTP/1.1\r\n\r\n"), format!("GET http://{host}:{port}/ HTTP/1.1\r\n\r\n")] {
                let said = ask(at, &request);
                assert!(said.starts_with("HTTP/1.1 403"), "{request}: {said}");
            }
        }
        for own in crate::platform::network::lan_addresses() {
            assert!(ask(at, &format!("CONNECT {own}:{port} HTTP/1.1\r\n\r\n")).starts_with("HTTP/1.1 403"), "{own}");
        }
        assert!(notes.lock().unwrap()[0].contains("127.0.0.1"), "the server's output says why");
    }

    #[test]
    fn the_badge_shows_a_connection_and_offline_cuts_it_and_refuses_the_next() {
        let quiet = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = quiet.local_addr().unwrap().port();
        let network = Arc::new(NetworkGate::new(false));
        let (gateway, at, notes) = gateway_on(|_| None, network.clone());
        let connect = || {
            let mut client = TcpStream::connect(at).unwrap();
            client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            write!(client, "CONNECT 127.0.0.1:{port} HTTP/1.1\r\n\r\n").unwrap();
            let mut first = [0u8; 12];
            client.read_exact(&mut first).unwrap();
            (client, String::from_utf8_lossy(&first).into_owned())
        };
        let shown_until = |count: usize| {
            let until = std::time::Instant::now() + Duration::from_secs(5);
            while network.view().active.len() != count && std::time::Instant::now() < until {
                thread::sleep(Duration::from_millis(10));
            }
            network.view().active
        };
        let (mut client, said) = connect();
        assert_eq!((said.as_str(), shown_until(1)), ("HTTP/1.1 200", vec!["An MCP server".to_string()]));
        let _held = quiet.accept().unwrap();

        network.set_offline(true);
        gateway.cut();
        client.read_to_end(&mut Vec::new()).expect("the connection ended");
        assert!(shown_until(0).is_empty());
        assert_eq!(connect().1, "HTTP/1.1 503");
        assert!(notes.lock().unwrap().iter().any(|note| note.contains("offline")));
        quiet.set_nonblocking(true).unwrap();
        assert!(quiet.accept().is_err(), "nothing was reached");

        network.set_offline(false);
        assert_eq!(connect().1, "HTTP/1.1 200", "it is back without starting anything again");
    }

    #[test]
    fn closing_it_ends_what_is_open() {
        let quiet = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = quiet.local_addr().unwrap().port();
        let (gateway, at, _) = gateway(|_| None);
        let mut client = TcpStream::connect(at).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(client, "CONNECT 127.0.0.1:{port} HTTP/1.1\r\n\r\n").unwrap();
        let mut first = [0u8; 12];
        client.read_exact(&mut first).unwrap();
        let _held = quiet.accept().unwrap();
        drop(gateway);
        let mut rest = Vec::new();
        client.read_to_end(&mut rest).expect("the connection ended");
        assert!(TcpStream::connect(at).is_err(), "nothing listens any more");
    }
}
