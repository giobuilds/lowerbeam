//! The command line in front of the window.
//!
//! `lowerbeam` with no subcommand is the app. `lowerbeam run` is one coding
//! run and `lowerbeam serve` keeps a saved launch up as the local API.
//! Parsing is separate from doing, so a bad invocation is refused (exit 2)
//! before the data folder is touched, the instance lock is taken or a window
//! is built.

use serde_json::Value;

use crate::types::LocalApiSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Run,
    Serve,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Inspect,
    Edit,
    Run,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Inspect => "inspect",
            Mode::Edit => "edit",
            Mode::Run => "run",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "inspect" => Some(Mode::Inspect),
            "edit" => Some(Mode::Edit),
            "run" => Some(Mode::Run),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCommand {
    /// None means the project Work last had open.
    pub project: Option<String>,
    pub task: String,
    pub mode: Mode,
    /// A saved model name, or a router model id. None is the last launch.
    pub model: Option<String>,
}

/// Keep a saved launch running as the local API. None is the last launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServeCommand {
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cli {
    App,
    Help(Command),
    Error { message: String, command: Option<Command> },
    Run(RunCommand),
    Serve(ServeCommand),
}

pub fn help_for(command: Command) -> String {
    match command {
        Command::Run => run_help(),
        Command::Serve => serve_help(),
    }
}

pub fn run_help() -> String {
    [
        "lowerbeam run --task TEXT [--project DIR] [--mode inspect|edit|run] [--model NAME]",
        "",
        "Ask the model to work on a project without opening the window. Quit the app",
        "first if it is open. The model is the one last launched there, or a server",
        "that session left running, and it is stopped when the run ends.",
        "The default mode is inspect: list, search and read. edit works on a copy",
        "and does not change the project; apply the copy from Work.",
        "",
        "--project DIR   Project folder. Defaults to the last project opened in Work.",
        "--task TEXT     What to ask. Required.",
        "--mode MODE     inspect (default), edit, or run.",
        "--model NAME    Which saved model to launch, or which router model to use.",
        "",
        "Exits 0 when the run answers. Any other outcome exits 1.",
    ]
    .join("\n")
}

pub fn serve_help() -> String {
    [
        "lowerbeam serve [--model NAME]",
        "",
        "Start the model last launched in the app, or the saved launch named here,",
        "and leave it running as a local OpenAI-compatible API. Quit the app first.",
        "The port and key are the ones set under Models > For other programs. With neither set, it takes",
        "a free port and makes a key, and prints both. Ctrl+C stops the server.",
        "A model whose saved settings will not fit on this card is not started.",
        "A mixture-of-experts model that does not fit in VRAM is started with its",
        "experts in system RAM (--cpu-moe), unless that launch already chose otherwise.",
        "",
        "--model NAME    Which saved model to launch. Defaults to the latest one.",
    ]
    .join("\n")
}

/// Why serve must not start. Network access without a key is refused here,
/// before anything is loaded, with the same reason the app uses.
pub fn serve_refusal(api: &LocalApiSettings) -> Option<String> {
    if api.lan && api.api_key.is_empty() {
        return Some(
            "Listening on the local network needs an API key. Set one in the app under Models > For other programs, or turn the network off."
                .into(),
        );
    }
    None
}

/// What serve prints once the model is up. Never claims the machine is alone
/// when the network is open. `key` is the one the server runs with: when it is
/// not the one that was set, it was made for this launch, and is shown nowhere
/// else.
pub fn serve_status_lines(api: &LocalApiSettings, key: Option<&str>) -> Vec<String> {
    let mut lines = Vec::new();
    if api.lan {
        lines.push("It is also open to other machines on this network.".to_string());
    }
    if !api.api_key.is_empty() {
        lines.push("Requests need the API key set in the app under Models > For other programs.".to_string());
    } else if let Some(key) = key {
        lines.push(format!("Requests need this API key, made for this launch: {key}"));
        lines.push("For a port and key that stay the same, set them in the app under Models > For other programs.".to_string());
    } else if !api.lan {
        lines.push("No API key is set. Only this machine can reach it.".to_string());
    }
    lines
}

/// Read our arguments out of the process arguments.
///
/// The first argument is the program. The first `run` or `serve` after it is
/// the command; anything before it is not ours and is ignored. No command
/// means open the window.
pub fn parse_cli(args: &[String]) -> Cli {
    let at = args
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, arg)| arg.as_str() == "run" || arg.as_str() == "serve")
        .map(|(index, _)| index);
    let Some(at) = at else { return Cli::App };
    let rest = &args[at + 1..];
    if args[at] == "serve" {
        parse_serve(rest)
    } else {
        parse_run(rest)
    }
}

fn fail(message: impl Into<String>, command: Command) -> Cli {
    Cli::Error {
        message: message.into(),
        command: Some(command),
    }
}

fn is_command_word(arg: &str) -> bool {
    arg == "run" || arg == "serve"
}

fn parse_run(rest: &[String]) -> Cli {
    if rest.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Cli::Help(Command::Run);
    }
    let mut project = None;
    let mut task: Option<String> = None;
    let mut mode = Mode::Inspect;
    let mut model = None;
    let mut index = 0;
    while index < rest.len() {
        let arg = rest[index].as_str();
        if matches!(arg, "--project" | "--task" | "--mode" | "--model") {
            index += 1;
            let value = match rest.get(index) {
                Some(value) if !value.is_empty() && !value.starts_with("--") => value.clone(),
                _ => return fail(format!("{arg} needs a value."), Command::Run),
            };
            match arg {
                "--project" => project = Some(value),
                "--task" => task = Some(value),
                "--model" => model = Some(value),
                _ => match Mode::parse(&value) {
                    Some(parsed) => mode = parsed,
                    None => return fail("--mode must be inspect, edit, or run.", Command::Run),
                },
            }
            index += 1;
            continue;
        }
        if is_command_word(arg) {
            return Cli::Error {
                message: "Pass one command: run or serve.".into(),
                command: None,
            };
        }
        if arg.starts_with("--") {
            return fail(format!("Unknown option {arg}."), Command::Run);
        }
        return fail(format!("Unexpected argument {arg}."), Command::Run);
    }
    let task = task.map(|text| text.trim().to_string()).unwrap_or_default();
    if task.is_empty() {
        return fail("--task is required.", Command::Run);
    }
    Cli::Run(RunCommand { project, task, mode, model })
}

fn parse_serve(rest: &[String]) -> Cli {
    if rest.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Cli::Help(Command::Serve);
    }
    let mut model = None;
    let mut index = 0;
    while index < rest.len() {
        let arg = rest[index].as_str();
        if arg == "--model" {
            index += 1;
            match rest.get(index) {
                Some(value) if !value.is_empty() && !value.starts_with("--") => model = Some(value.clone()),
                _ => return fail("--model needs a value.", Command::Serve),
            }
            index += 1;
            continue;
        }
        if is_command_word(arg) {
            return Cli::Error {
                message: "Pass one command: run or serve.".into(),
                command: None,
            };
        }
        if arg.starts_with("--") {
            return fail(format!("Unknown option {arg}."), Command::Serve);
        }
        return fail(format!("Unexpected argument {arg}."), Command::Serve);
    }
    Cli::Serve(ServeCommand { model })
}

/// One line for the terminal. The answer itself is printed once, at the end.
pub fn format_event(event: &Value) -> Option<String> {
    let kind = event.get("type").and_then(Value::as_str)?;
    let field = |name: &str| event.get(name).and_then(Value::as_str).unwrap_or("");
    match kind {
        "run.started" => Some(format!(
            "started {} on {}",
            event.get("mode").and_then(Value::as_str).unwrap_or("inspect"),
            field("model")
        )),
        "project.facts" => {
            let files: Vec<&str> = event
                .get("files")
                .and_then(Value::as_array)
                .map(|files| files.iter().filter_map(|f| f.get("path").and_then(Value::as_str)).collect())
                .unwrap_or_default();
            (!files.is_empty()).then(|| format!("notes {}", files.join(", ")))
        }
        "model.request" => Some(format!("round {}", event.get("round").and_then(Value::as_u64).unwrap_or(0))),
        "model.response" => {
            let say = field("say");
            (!say.is_empty()).then(|| format!("say {}", one_line(say)))
        }
        "tool.call" => Some(format!("tool {}", field("name"))),
        "tool.result" => {
            let verdict = if event.get("denied").and_then(Value::as_bool).unwrap_or(false) {
                "denied"
            } else if event.get("ok").and_then(Value::as_bool).unwrap_or(false) {
                "ok"
            } else {
                "failed"
            };
            Some(format!("{verdict} {}", one_line(field("summary"))))
        }
        "command.finished" => {
            let code = event.get("exitCode").and_then(Value::as_i64).map(|c| c.to_string());
            Some(format!("command {} {}", code.as_deref().unwrap_or("no exit"), one_line(field("command"))))
        }
        "checkpoint" => Some(format!("checkpoint {}", field("reason"))),
        "reminder" => Some(format!("reminder before round {}", event.get("round").and_then(Value::as_u64).unwrap_or(0))),
        "repeat_guard" => Some(if field("action") == "stop" {
            format!("stopped: {}", field("rule"))
        } else {
            format!("repeat {}", field("rule"))
        }),
        "work_check" => Some(format!("not confirmed: {}", field("problem"))),
        "snapshot.started" => Some("compacting".to_string()),
        "snapshot" => Some(if event.get("accepted").and_then(Value::as_bool).unwrap_or(false) {
            "snapshot kept".to_string()
        } else {
            format!("snapshot refused: {}", field("reason"))
        }),
        _ => None,
    }
}

/// 0 only when the run answered.
pub fn exit_code_for(outcome: &str) -> i32 {
    if outcome == "answered" {
        0
    } else {
        1
    }
}

fn one_line(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > 160 {
        format!("{}...", line.chars().take(157).collect::<String>())
    } else {
        line
    }
}

/// The saved launch to start when nothing is already running: the latest one,
/// unless a name is given. A name matches the model's file name, its full
/// path, or the end of its path.
pub fn pick_profile(profiles: &[Value], model: Option<&str>) -> Option<Value> {
    let mut latest: Vec<&Value> = profiles.iter().collect();
    latest.sort_by(|a, b| used_at(b).total_cmp(&used_at(a)));
    let Some(model) = model else { return latest.first().map(|p| (*p).clone()) };
    let needle = model.to_lowercase();
    latest
        .into_iter()
        .find(|profile| {
            let name = text(profile, "modelName").to_lowercase();
            let path = text(profile, "modelPath");
            name == needle || path == model || crate::paths::ends_in(path, model)
        })
        .cloned()
}

fn used_at(profile: &Value) -> f64 {
    profile.get("lastUsedAt").and_then(Value::as_f64).unwrap_or(0.0)
}

fn text<'a>(profile: &'a Value, key: &str) -> &'a str {
    profile.get(key).and_then(Value::as_str).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn api(lan: bool, key: &str) -> LocalApiSettings {
        LocalApiSettings {
            port: None,
            api_key: key.into(),
            lan,
        }
    }

    #[test]
    fn no_command_opens_the_window() {
        assert_eq!(parse_cli(&args(&["lowerbeam"])), Cli::App);
        assert_eq!(parse_cli(&args(&["/usr/bin/lowerbeam", "--some-flag"])), Cli::App);
        // The program itself is never the command.
        assert_eq!(parse_cli(&args(&["run"])), Cli::App);
    }

    #[test]
    fn run_help_explains_the_command() {
        assert_eq!(parse_cli(&args(&["lowerbeam", "run", "--help"])), Cli::Help(Command::Run));
        assert_eq!(parse_cli(&args(&["lowerbeam", "run", "-h"])), Cli::Help(Command::Run));
        assert!(run_help().contains("--task"));
    }

    #[test]
    fn project_task_mode_and_model_are_kept() {
        let parsed = parse_cli(&args(&[
            "lowerbeam", "run", "--project", "/work/demo", "--task", "Where is the grant?", "--mode", "edit", "--model",
            "Ornith.gguf",
        ]));
        assert_eq!(
            parsed,
            Cli::Run(RunCommand {
                project: Some("/work/demo".into()),
                task: "Where is the grant?".into(),
                mode: Mode::Edit,
                model: Some("Ornith.gguf".into()),
            })
        );
    }

    #[test]
    fn the_default_mode_is_inspect_and_the_task_is_trimmed() {
        let Cli::Run(run) = parse_cli(&args(&["lowerbeam", "run", "--task", "  look around  "])) else {
            panic!("expected a run");
        };
        assert_eq!(run.mode, Mode::Inspect);
        assert_eq!(run.project, None);
        assert_eq!(run.task, "look around");
    }

    #[test]
    fn a_missing_task_a_bad_mode_or_an_unknown_argument_is_refused() {
        for bad in [
            &["lowerbeam", "run"][..],
            &["lowerbeam", "run", "--mode", "yolo", "--task", "x"],
            &["lowerbeam", "run", "--task"],
            &["lowerbeam", "run", "--task", "   "],
            &["lowerbeam", "run", "--task", "x", "--nope"],
            &["lowerbeam", "run", "--task", "x", "extra"],
            &["lowerbeam", "run", "--task", "--mode", "edit"],
        ] {
            assert!(matches!(parse_cli(&args(bad)), Cli::Error { command: Some(Command::Run), .. }), "{bad:?}");
        }
    }

    #[test]
    fn serve_names_a_saved_model_or_takes_the_latest() {
        assert_eq!(
            parse_cli(&args(&["lowerbeam", "serve", "--model", "Ornith.gguf"])),
            Cli::Serve(ServeCommand { model: Some("Ornith.gguf".into()) })
        );
        assert_eq!(parse_cli(&args(&["lowerbeam", "serve"])), Cli::Serve(ServeCommand { model: None }));
    }

    #[test]
    fn serve_help_explains_the_command() {
        assert_eq!(parse_cli(&args(&["lowerbeam", "serve", "--help"])), Cli::Help(Command::Serve));
        assert!(serve_help().contains("--model"));
    }

    #[test]
    fn a_bare_model_an_extra_argument_or_both_commands_is_refused() {
        assert!(matches!(
            parse_cli(&args(&["lowerbeam", "serve", "--model"])),
            Cli::Error { command: Some(Command::Serve), .. }
        ));
        assert!(matches!(
            parse_cli(&args(&["lowerbeam", "serve", "extra"])),
            Cli::Error { command: Some(Command::Serve), .. }
        ));
        for both in [&["lowerbeam", "run", "--task", "x", "serve"][..], &["lowerbeam", "serve", "run"]] {
            let Cli::Error { message, command } = parse_cli(&args(both)) else { panic!("{both:?}") };
            assert_eq!(message, "Pass one command: run or serve.");
            assert_eq!(command, None);
        }
    }

    #[test]
    fn a_value_may_be_the_word_of_the_other_command() {
        // A model or a task can be called anything, including "run".
        assert_eq!(
            parse_cli(&args(&["lowerbeam", "serve", "--model", "run"])),
            Cli::Serve(ServeCommand { model: Some("run".into()) })
        );
        let Cli::Run(run) = parse_cli(&args(&["lowerbeam", "run", "--task", "serve"])) else { panic!() };
        assert_eq!(run.task, "serve");
    }

    #[test]
    fn serve_refuses_the_network_without_a_key_and_never_says_the_machine_is_alone_when_it_is_open() {
        let reason = serve_refusal(&api(true, "")).unwrap();
        assert!(reason.contains("Set one in the app under Models > For other programs"));
        assert_eq!(serve_refusal(&api(false, "")), None);
        assert_eq!(serve_refusal(&api(true, "k")), None);
        let open = serve_status_lines(&api(true, ""), None).join("\n");
        assert!(open.contains("other machines"));
        assert!(!open.to_lowercase().contains("only this machine"));
        assert!(serve_status_lines(&api(false, ""), None).join("\n").contains("Only this machine can reach it"));
        // A key that was set is not printed; one made for this launch has to be.
        let set = serve_status_lines(&api(false, "k3y"), Some("k3y")).join("\n");
        assert!(set.contains("Requests need the API key") && !set.contains("k3y"));
        let made = serve_status_lines(&api(false, ""), Some("abc123")).join("\n");
        assert!(made.contains("made for this launch: abc123") && !made.contains("No API key"));
    }

    #[test]
    fn a_tool_call_is_one_line_and_only_an_answer_exits_zero() {
        assert_eq!(
            format_event(&json!({"type": "tool.call", "name": "read_file", "args": {"path": "a.ts"}})),
            Some("tool read_file".into())
        );
        assert_eq!(
            format_event(&json!({"type": "tool.result", "ok": false, "denied": true, "summary": "outside\nthe grant"})),
            Some("denied outside the grant".into())
        );
        assert_eq!(format_event(&json!({"type": "tool.result", "ok": true, "denied": false, "summary": "3 files"})), Some("ok 3 files".into()));
        assert_eq!(format_event(&json!({"type": "tool.result", "ok": false, "denied": false, "summary": "no such file"})), Some("failed no such file".into()));
        assert_eq!(
            format_event(&json!({"type": "run.started", "mode": "edit", "model": "Ornith.gguf"})),
            Some("started edit on Ornith.gguf".into())
        );
        assert_eq!(format_event(&json!({"type": "model.request", "round": 2})), Some("round 2".into()));
        assert_eq!(format_event(&json!({"type": "model.response", "say": ""})), None);
        assert_eq!(format_event(&json!({"type": "model.response", "say": "looking\n  now"})), Some("say looking now".into()));
        assert_eq!(format_event(&json!({"type": "repeat_guard", "action": "stop", "rule": "same call"})), Some("stopped: same call".into()));
        assert_eq!(
            format_event(&json!({"type": "run.finished", "outcome": "answered", "answer": "done"})),
            None
        );
        assert_eq!(format_event(&json!({"no": "type"})), None);
        let long = "x".repeat(400);
        assert_eq!(format_event(&json!({"type": "tool.result", "ok": true, "summary": long})).unwrap().chars().count(), 3 + 160);
        assert_eq!(exit_code_for("answered"), 0);
        assert_eq!(exit_code_for("error"), 1);
        assert_eq!(exit_code_for("rounds"), 1);
        assert_eq!(exit_code_for("cancelled"), 1);
        assert_eq!(exit_code_for("running"), 1);
    }

    #[test]
    fn no_name_means_the_latest_launch_and_a_name_has_to_match_one() {
        let older = json!({"modelName": "old.gguf", "modelPath": "/models/old.gguf", "lastUsedAt": 1});
        let newer = json!({
            "modelName": "Ornith-1.5-9B-Q4_K_M.gguf",
            "modelPath": "/models/Ornith-1.5-9B-Q4_K_M.gguf",
            "lastUsedAt": 2
        });
        let both = [older.clone(), newer.clone()];
        assert_eq!(pick_profile(&both, None), Some(newer.clone()));
        assert_eq!(pick_profile(&both, Some("old.gguf")), Some(older.clone()));
        assert_eq!(pick_profile(&both, Some("OLD.GGUF")), Some(older.clone()));
        assert_eq!(pick_profile(&both, Some("/models/Ornith-1.5-9B-Q4_K_M.gguf")), Some(newer));
        assert_eq!(pick_profile(&both, Some("missing")), None);
        assert_eq!(pick_profile(&[], None), None);
    }
}
