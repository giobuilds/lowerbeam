#!/usr/bin/env bash
# Installs and starts the built packages on the systems the README names.
#
#   scripts/start-packages.sh [folder with the AppImage, .deb and .rpm]
#
# An AppImage carries the libraries of the system it was built on, and those
# need a glibc at least as new. So a package can work where it was built and
# not open at all elsewhere, which no test on one machine can show.
#
# Each system is a container that is removed afterwards. A package passes when
# its window has loaded and called the Rust side. Needs Docker or Podman, and
# the network to fetch the systems and what the packages depend on.
set -uo pipefail

if [ "${1:-}" = "--inside" ]; then
  kind=$2
  export HOME=/tmp/home XDG_RUNTIME_DIR=/tmp/run DEBIAN_FRONTEND=noninteractive
  mkdir -p "$HOME" "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"
  # GitHub's machines have a mirror of Ubuntu beside them. The public servers
  # can take minutes from there.
  if [ -n "${GITHUB_ACTIONS:-}" ] && [ -f /etc/apt/sources.list.d/ubuntu.sources ]; then
    sed -i -E 's#http://(archive|security)\.ubuntu\.com#http://azure.archive.ubuntu.com#' /etc/apt/sources.list.d/ubuntu.sources
  fi
  {
    case $kind in
      deb) apt-get update -qq && apt-get install -y -qq xvfb dbus procps /packages/*.deb ;;
      dnf) dnf -q -y install xorg-x11-server-Xvfb dbus-daemon procps-ng /packages/*.rpm ;;
      zypper) zypper -q -n --no-gpg-checks install --allow-unsigned-rpm xorg-x11-server-Xvfb dbus-1 dbus-1-daemon procps gzip tar /packages/*.rpm ;;
      # No package of its own. These are on every Arch desktop, and an AppImage leaves them out.
      pacman) pacman -Syu --noconfirm --needed xorg-server-xvfb dbus procps-ng fribidi harfbuzz fontconfig freetype2 mesa libglvnd ;;
    esac
  } > /tmp/install.log 2>&1 || { echo "  FAIL install"; tail -n 15 /tmp/install.log; exit 1; }
  # Bash counts the seconds. A check that takes too long shows here where.
  echo "  ok   installs (${SECONDS} s)"

  Xvfb :9 -screen 0 1280x900x24 > /dev/null 2>&1 &
  export DISPLAY=:9 GDK_BACKEND=x11 LIBGL_ALWAYS_SOFTWARE=1 WEBKIT_DISABLE_DMABUF_RENDERER=1 WEBKIT_DISABLE_COMPOSITING_MODE=1
  sleep 1
  failed=0
  starts() {
    local name=$1 since=$SECONDS; shift
    # Emptied before the start, which happens beside this. Otherwise what the
    # package before it said can count for this one, on a busy computer.
    : > /tmp/app.log
    dbus-run-session -- "$@" >> /tmp/app.log 2>&1 &
    local app=$!
    for _ in $(seq 60); do
      grep -q 'lowerbeam-bridge shell_info ok' /tmp/app.log && break
      kill -0 "$app" 2>/dev/null || break
      sleep 0.5
    done
    sleep 2
    if grep -q 'lowerbeam-bridge shell_info ok' /tmp/app.log && kill -0 "$app" 2>/dev/null; then
      echo "  ok   $name starts"
    else
      echo "  FAIL $name does not start: $(kill -0 "$app" 2>/dev/null && echo 'it is there, and its window did not load' || echo 'it ended')"
      tail -n 15 /tmp/app.log
      failed=1
    fi
    # The process name, not the command line: this script's path has it too.
    pkill -x lowerbeam
    wait "$app" 2>/dev/null
    echo "  ok   $name has ended ($((SECONDS - since)) s)"
  }
  # The llama.cpp inside, on a system that has nothing installed for it.
  answers() {
    if "$2" version > /tmp/llama.log 2>&1; then echo "  ok   the llama.cpp in $1 runs"; else echo "  FAIL the llama.cpp in $1 does not run"; tail -n 5 /tmp/llama.log; failed=1; fi
  }
  [ "$kind" = pacman ] || answers 'the package' /usr/lib/Lowerbeam/llama.cpp/llama
  (cd /tmp && /packages/Lowerbeam.AppImage --appimage-extract 'usr/lib/Lowerbeam/llama.cpp/*' > /dev/null)
  answers 'the AppImage' /tmp/squashfs-root/usr/lib/Lowerbeam/llama.cpp/llama
  [ "$kind" = pacman ] || starts "the $([ "$kind" = deb ] && echo .deb || echo .rpm)" lowerbeam
  starts 'the AppImage' /packages/Lowerbeam.AppImage --appimage-extract-and-run
  exit "$failed"
fi

packages=$(cd "${1:-dist}" && pwd) || exit 1
script=$(cd "$(dirname "$0")" && pwd)/$(basename "$0")
engine=$(command -v docker || command -v podman) || { echo 'Needs Docker or Podman.'; exit 1; }
for file in "$packages"/Lowerbeam.AppImage "$packages"/*.deb "$packages"/*.rpm; do
  [ -e "$file" ] || { echo "There is no $(basename "$file") in $packages."; exit 1; }
done

# The oldest system the README names, and the newest, of each kind.
systems=(
  'docker.io/library/ubuntu:24.04 deb'
  'docker.io/library/ubuntu:26.04 deb'
  'docker.io/library/debian:13 deb'
  'docker.io/library/fedora:latest dnf'
  'docker.io/opensuse/leap:16.0 zypper'
  'docker.io/library/archlinux:latest pacman'
)
logs=$(mktemp -d)
trap 'rm -rf "$logs"' EXIT
running=()
for i in "${!systems[@]}"; do
  read -r image kind <<< "${systems[$i]}"
  # Privileged, because newer systems load their icons in a sandbox of their own.
  timeout 600 "$engine" run --rm --init --privileged --security-opt label=disable --shm-size=1g -e GITHUB_ACTIONS \
    -v "$packages:/packages:ro" -v "$script:/start-packages.sh:ro" \
    "$image" bash /start-packages.sh --inside "$kind" > "$logs/$i" 2>&1 &
  running+=($!)
done
status=0
for i in "${!systems[@]}"; do
  wait "${running[$i]}"
  code=$?
  echo "${systems[$i]%% *}"
  grep -E '^  (ok|FAIL)' "$logs/$i"
  if [ "$code" -ne 0 ]; then
    status=1
    [ "$code" -eq 124 ] && echo '  FAIL took longer than 10 minutes'
    grep -vE '^  (ok|FAIL)' "$logs/$i" | tail -n 25 | sed 's/^/       /'
  fi
done
[ "$status" -eq 0 ] && echo && echo 'All packages start.'
exit "$status"
