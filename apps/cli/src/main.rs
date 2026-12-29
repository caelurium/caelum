mod mcp;

use std::{path::PathBuf, process::ExitCode};

use caelum_core::projects::Project;
use clap::{Parser, Subcommand, ValueEnum};

use terminal::Conversation;

type Error = Box<dyn std::error::Error>;

#[derive(Debug, Parser)]
#[command(name = "caelum", version, about = "Your code. New horizons.")]
struct Cli {
    /// Agent provider to use for terminal workflows.
    #[arg(long, value_enum, global = true, default_value_t = ProviderKind::Codex)]
    provider: ProviderKind,
    /// Open this project in the desktop app (defaults to the current directory).
    #[arg(value_name = "PROJECT")]
    project: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<CommandKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ProviderKind {
    Codex,
    Opencode,
    Antigravity,
}

#[derive(Debug, Subcommand)]
enum CommandKind {
    /// Serve the running desktop's session tools over MCP stdio.
    Mcp {
        /// Register this executable in the global OpenCode configuration and exit.
        #[arg(long)]
        register_opencode: bool,
    },
    /// Start an interactive agent session.
    Chat {
        #[arg(value_name = "PROJECT")]
        project: Option<PathBuf>,
        /// Resume an existing provider session instead of starting a new one.
        #[arg(short, long, value_name = "ID")]
        session: Option<String>,
    },
    /// Send a task to an agent and print its response.
    Run {
        prompt: String,
        #[arg(short, long, value_name = "PROJECT")]
        project: Option<PathBuf>,
        /// Continue an existing provider session.
        #[arg(short, long, value_name = "ID")]
        session: Option<String>,
    },
    /// List provider sessions for a project.
    Sessions {
        #[arg(value_name = "PROJECT")]
        project: Option<PathBuf>,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("caelum: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), Error> {
    match cli.command {
        Some(CommandKind::Mcp { register_opencode }) => mcp::run(register_opencode),
        Some(CommandKind::Chat { project, session }) => {
            Conversation::open(cli.provider, open_project(project)?, session.as_deref())?.chat()
        }
        Some(CommandKind::Run {
            prompt,
            project,
            session,
        }) => Conversation::open(cli.provider, open_project(project)?, session.as_deref())?
            .run(&prompt),
        Some(CommandKind::Sessions { project }) => {
            terminal::list_sessions(cli.provider, open_project(project)?)
        }
        None => launch_project_in_desktop(open_project(cli.project)?),
    }
}

fn open_project(path: Option<PathBuf>) -> Result<Project, Error> {
    let path = match path {
        Some(path) => path,
        None => std::env::current_dir()
            .map_err(|error| format!("could not determine the current directory: {error}"))?,
    };
    Ok(Project::open(path)?)
}

#[cfg(target_os = "macos")]
fn launch_project_in_desktop(project: Project) -> Result<(), Error> {
    let output = std::process::Command::new("open")
        .args(["-a", "Caelum"])
        .arg(caelum_core::desktop::project_url(project.path())?)
        .output()
        .map_err(|error| {
            format!("could not launch Caelum.app: {error}. Install the desktop app first.")
        })?;
    if !output.status.success() {
        let details = String::from_utf8_lossy(&output.stderr);
        let details = details.trim();
        return Err(format!(
            "could not open the Caelum desktop app{}; install Caelum.app or set up the desktop build",
            if details.is_empty() { String::new() } else { format!(": {details}") }
        )
        .into());
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn launch_project_in_desktop(_: Project) -> Result<(), Error> {
    Err("desktop project launching is currently supported on macOS only; use `caelum chat` or `caelum run` for terminal workflows".into())
}

mod provider {
    use std::{path::Path, sync::Arc};

    use caelum_core::{
        antigravity::AntigravityProvider, approvals::ApprovalBroker, codex::CodexProvider,
        opencode::OpenCodeProvider, processes::ProcessRegistry, questions::QuestionBroker,
    };

    use super::{events::Stream, Error, ProviderKind};

    pub(super) struct Session {
        pub id: String,
        pub title: Option<String>,
    }

    impl Session {
        fn new(id: String, title: impl Into<Option<String>>) -> Self {
            Self {
                id,
                title: title.into().filter(|title| !title.trim().is_empty()),
            }
        }
    }

    enum Client {
        Codex(CodexProvider),
        OpenCode(OpenCodeProvider),
        Antigravity(AntigravityProvider),
    }

    pub(super) struct Agent {
        client: Client,
        pub approvals: ApprovalBroker,
        processes: Arc<ProcessRegistry>,
    }

    impl Agent {
        pub fn new(kind: ProviderKind) -> Self {
            let processes = Arc::new(ProcessRegistry::default());
            let approvals = ApprovalBroker::default();
            let questions = QuestionBroker::disabled();
            let client = match kind {
                ProviderKind::Codex => Client::Codex(CodexProvider::new(
                    processes.clone(),
                    approvals.clone(),
                    questions,
                )),
                ProviderKind::Opencode => {
                    Client::OpenCode(OpenCodeProvider::new(approvals.clone(), questions))
                }
                ProviderKind::Antigravity => Client::Antigravity(AntigravityProvider::new(
                    processes.clone(),
                    approvals.clone(),
                    questions,
                )),
            };
            Self {
                client,
                approvals,
                processes,
            }
        }

        pub fn name(&self) -> &'static str {
            match self.client {
                Client::Codex(_) => "codex",
                Client::OpenCode(_) => "opencode",
                Client::Antigravity(_) => "antigravity",
            }
        }

        pub fn subscribe(&self) -> Stream {
            match &self.client {
                Client::Codex(client) => Stream::Codex(client.subscribe()),
                Client::OpenCode(client) => Stream::OpenCode(client.subscribe()),
                Client::Antigravity(client) => Stream::Antigravity(client.subscribe()),
            }
        }

        pub fn open_session(&self, path: &Path, resume: Option<&str>) -> Result<Session, Error> {
            Ok(match &self.client {
                Client::Codex(client) => {
                    let thread = match resume {
                        Some(id) => client.resume_session(path, id)?,
                        None => client.start_session(path)?,
                    }
                    .thread;
                    Session::new(thread.id, thread.name)
                }
                Client::OpenCode(client) => {
                    let session = match resume {
                        Some(id) => client.resume_session(path, id)?,
                        None => client.start_session(path)?,
                    }
                    .session;
                    Session::new(session.id, session.title)
                }
                Client::Antigravity(client) => {
                    let session = match resume {
                        Some(id) => client.resume_session(path, id)?.0,
                        None => client.start_session_with_options(path, None, None, None)?,
                    }
                    .session;
                    Session::new(session.id, session.title)
                }
            })
        }

        pub fn send_prompt(&self, path: &Path, id: &str, prompt: &str) -> Result<(), Error> {
            match &self.client {
                Client::Codex(client) => client.send_prompt(path, id, prompt)?,
                Client::OpenCode(client) => client.send_prompt(path, id, prompt)?,
                Client::Antigravity(client) => {
                    client.send_prompt_with_options(path, id, prompt, None, None, None)?
                }
            }
            Ok(())
        }

        pub fn list_sessions(&self, path: &Path) -> Result<Vec<Session>, Error> {
            Ok(match &self.client {
                Client::Codex(client) => client
                    .list_sessions(path)?
                    .threads
                    .into_iter()
                    .map(|thread| Session::new(thread.id, thread.name.unwrap_or(thread.preview)))
                    .collect(),
                Client::OpenCode(client) => client
                    .list_sessions(path)?
                    .sessions
                    .into_iter()
                    .map(|session| Session::new(session.id, session.title))
                    .collect(),
                Client::Antigravity(client) => client
                    .list_sessions(path)?
                    .sessions
                    .into_iter()
                    .map(|session| Session::new(session.id, session.title))
                    .collect(),
            })
        }
    }

    impl Drop for Agent {
        fn drop(&mut self) {
            match &self.client {
                Client::Codex(client) => {
                    client.shutdown();
                    self.approvals.shutdown();
                }
                Client::OpenCode(client) => {
                    self.approvals.shutdown();
                    client.shutdown();
                }
                Client::Antigravity(client) => {
                    self.approvals.shutdown();
                    client.shutdown();
                }
            }
            self.processes.shutdown();
        }
    }
}

mod terminal {
    use std::{
        collections::HashSet,
        io::{self, Write},
        sync::mpsc::{Receiver, RecvTimeoutError},
    };

    use caelum_core::projects::Project;
    use caelum_protocol::{ApprovalDecision, ApprovalPrompt};

    use super::{
        events::{EventOutcome, OpenCodeTurn, Stream, TurnStatus},
        provider::Agent,
        Error, ProviderKind,
    };

    pub(super) fn list_sessions(kind: ProviderKind, project: Project) -> Result<(), Error> {
        let agent = Agent::new(kind);
        let sessions = agent.list_sessions(project.path())?;
        if sessions.is_empty() {
            println!(
                "No {} sessions for {}.",
                agent.name(),
                project.path().display()
            );
        }
        for session in sessions {
            match session.title {
                Some(title) => println!("{}\t{}", session.id, title.replace('\n', " ")),
                None => println!("{}", session.id),
            }
        }
        Ok(())
    }

    pub(super) struct Conversation {
        events: Stream,
        approvals: Receiver<Vec<ApprovalPrompt>>,
        agent: Agent,
        project: Project,
        id: String,
    }

    impl Conversation {
        pub fn open(
            kind: ProviderKind,
            project: Project,
            resume: Option<&str>,
        ) -> Result<Self, Error> {
            let agent = Agent::new(kind);
            let events = agent.subscribe();
            let approvals = agent.approvals.subscribe();
            let session = agent.open_session(project.path(), resume)?;
            let id = session.id;
            match session.title {
                Some(title) => eprintln!("{} session: {id} ({title})", agent.name()),
                None => eprintln!("{} session: {id}", agent.name()),
            }
            Ok(Self {
                events,
                approvals,
                agent,
                project,
                id,
            })
        }

        pub fn chat(&self) -> Result<(), Error> {
            let stdin = io::stdin();
            let mut input = String::new();
            loop {
                eprint!("\n> ");
                io::stderr().flush()?;
                input.clear();
                if stdin.read_line(&mut input)? == 0 {
                    break;
                }
                match input.trim() {
                    "" => continue,
                    "/quit" | "/exit" => break,
                    prompt => match self.turn(prompt)? {
                        TurnStatus::Completed => {}
                        TurnStatus::Failed => {
                            eprintln!("The provider reported that this turn failed.")
                        }
                        TurnStatus::Interrupted => eprintln!("Turn interrupted."),
                    },
                }
            }
            Ok(())
        }

        pub fn run(&self, prompt: &str) -> Result<(), Error> {
            let name = self.agent.name();
            match self.turn(prompt)? {
                TurnStatus::Completed => Ok(()),
                TurnStatus::Failed => Err(format!("{name} turn failed").into()),
                TurnStatus::Interrupted => Err(format!("{name} turn was interrupted").into()),
            }
        }

        fn turn(&self, prompt: &str) -> Result<TurnStatus, Error> {
            self.agent
                .send_prompt(self.project.path(), &self.id, prompt)?;
            let mut handled = HashSet::new();
            let mut turn = OpenCodeTurn::AwaitingStart;
            loop {
                self.handle_approvals(&mut handled)?;
                match self.events.recv(&self.id, turn) {
                    Ok(EventOutcome::Ignore) | Err(RecvTimeoutError::Timeout) => {}
                    Ok(EventOutcome::Started) => turn = OpenCodeTurn::Started,
                    Ok(EventOutcome::Output(text)) => {
                        print!("{text}");
                        io::stdout().flush()?;
                    }
                    Ok(EventOutcome::Activity(activity)) => eprintln!("\n[{activity}]"),
                    Ok(EventOutcome::Disconnected(error)) => return Err(error.into()),
                    Ok(EventOutcome::Finished(status)) => {
                        println!();
                        return Ok(status);
                    }
                    Err(RecvTimeoutError::Disconnected) => {
                        return Err(
                            format!("{} event stream disconnected", self.agent.name()).into()
                        )
                    }
                }
            }
        }

        fn handle_approvals(&self, handled: &mut HashSet<String>) -> Result<(), Error> {
            let Some(prompts) = self.approvals.try_iter().last() else {
                return Ok(());
            };
            let path = self.project.path().to_string_lossy();
            for request in prompts {
                if request.project_path != path || !handled.insert(request.attempt.clone()) {
                    continue;
                }
                eprintln!("\n{}", request.summary);
                if !request.description.is_empty() {
                    eprintln!("{}", request.description);
                }
                eprint!("Allow this action once? [y/N] ");
                io::stderr().flush()?;
                let mut answer = String::new();
                io::stdin().read_line(&mut answer)?;
                let answer = answer.trim();
                let decision =
                    if answer.eq_ignore_ascii_case("y") || answer.eq_ignore_ascii_case("yes") {
                        ApprovalDecision::AllowOnce
                    } else {
                        ApprovalDecision::Deny
                    };
                self.agent.approvals.resolve_prompt(&request, decision)?;
            }
            Ok(())
        }
    }
}

mod events {
    use std::{
        sync::mpsc::{Receiver, RecvTimeoutError},
        time::Duration,
    };

    use caelum_protocol::{AntigravityEvent, CodexEvent, OpenCodeEvent};
    use serde_json::Value;

    pub(super) enum Stream {
        Codex(Receiver<CodexEvent>),
        OpenCode(Receiver<OpenCodeEvent>),
        Antigravity(Receiver<AntigravityEvent>),
    }

    impl Stream {
        pub fn recv(&self, id: &str, turn: OpenCodeTurn) -> Result<EventOutcome, RecvTimeoutError> {
            // Approval prompts arrive on a separate channel, even during quiet turns.
            let timeout = Duration::from_millis(100);
            Ok(match self {
                Self::Codex(rx) => codex(&rx.recv_timeout(timeout)?, id),
                Self::OpenCode(rx) => opencode(&rx.recv_timeout(timeout)?, id, turn),
                Self::Antigravity(rx) => antigravity(&rx.recv_timeout(timeout)?, id),
            })
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    pub(super) enum TurnStatus {
        Completed,
        Failed,
        Interrupted,
    }

    #[derive(Clone, Copy)]
    pub(super) enum OpenCodeTurn {
        AwaitingStart,
        Started,
    }

    #[derive(Debug, Default, PartialEq, Eq)]
    pub(super) enum EventOutcome {
        #[default]
        Ignore,
        Started,
        Output(String),
        Activity(String),
        Finished(TurnStatus),
        Disconnected(&'static str),
    }

    fn antigravity(event: &AntigravityEvent, id: &str) -> EventOutcome {
        if event.method == "antigravity/processExited" {
            return EventOutcome::Disconnected("Antigravity ACP server exited unexpectedly");
        }
        if event.session_id.as_deref() != Some(id) {
            return EventOutcome::Ignore;
        }
        let params = &event.params;
        match event.method.as_str() {
            "agent_message_chunk" => params["content"]["text"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|text| EventOutcome::Output(text.into()))
                .unwrap_or_default(),
            "tool_call" => {
                let label = params["title"]
                    .as_str()
                    .or_else(|| params["name"].as_str())
                    .unwrap_or("tool");
                EventOutcome::Activity(format!("Antigravity tool: {label}"))
            }
            "antigravity/turnCompleted" => {
                EventOutcome::Finished(match params["stopReason"].as_str() {
                    Some("cancelled") => TurnStatus::Interrupted,
                    Some("error") => TurnStatus::Failed,
                    _ => TurnStatus::Completed,
                })
            }
            _ => EventOutcome::Ignore,
        }
    }

    fn codex(event: &CodexEvent, id: &str) -> EventOutcome {
        if event.method == "codex/processExited" {
            return EventOutcome::Disconnected("Codex app-server exited unexpectedly");
        }
        let params = &event.params;
        if params["threadId"].as_str() != Some(id) {
            return EventOutcome::Ignore;
        }
        match event.method.as_str() {
            "item/agentMessage/delta" => params["delta"]
                .as_str()
                .map(|delta| EventOutcome::Output(delta.into()))
                .unwrap_or_default(),
            "item/started" => {
                let item = &params["item"];
                let activity = match item["type"].as_str().unwrap_or("tool") {
                    "commandExecution" => item
                        .get("command")
                        .map(|command| format!("Running command: {}", format_command(command))),
                    "fileChange" => Some("Preparing file changes".to_owned()),
                    "webSearch" => item["query"]
                        .as_str()
                        .map(|query| format!("Searching the web: {query}")),
                    "reasoning" => None,
                    kind => Some(format!("Codex activity: {kind}")),
                };
                activity.map(EventOutcome::Activity).unwrap_or_default()
            }
            "item/commandExecution/outputDelta" => params["delta"]
                .as_str()
                .map(|delta| EventOutcome::Activity(format!("Command output:\n{delta}")))
                .unwrap_or_default(),
            "turn/completed" => {
                let status = &params["turn"]["status"];
                EventOutcome::Finished(match status["type"].as_str().or_else(|| status.as_str()) {
                    Some("failed") => TurnStatus::Failed,
                    Some("interrupted") => TurnStatus::Interrupted,
                    _ => TurnStatus::Completed,
                })
            }
            _ => EventOutcome::Ignore,
        }
    }

    fn opencode(event: &OpenCodeEvent, id: &str, turn: OpenCodeTurn) -> EventOutcome {
        if event.event_type == "server.disconnected" {
            return EventOutcome::Disconnected("OpenCode server disconnected");
        }
        let data = &event.data;
        if data["sessionID"].as_str() != Some(id) {
            return EventOutcome::Ignore;
        }
        match event.event_type.as_str() {
            "session.execution.started" => EventOutcome::Started,
            "session.text.delta" => data
                .get("delta")
                .or_else(|| data.get("text"))
                .and_then(Value::as_str)
                .map(|delta| EventOutcome::Output(delta.into()))
                .unwrap_or_default(),
            "session.tool.called" => data
                .get("name")
                .or_else(|| data.get("tool"))
                .and_then(Value::as_str)
                .map(|name| EventOutcome::Activity(format!("Using tool: {name}")))
                .unwrap_or_default(),
            "session.execution.failed" => EventOutcome::Finished(TurnStatus::Failed),
            "session.execution.interrupted" => EventOutcome::Finished(TurnStatus::Interrupted),
            "session.execution.succeeded" => EventOutcome::Finished(TurnStatus::Completed),
            "session.idle" if matches!(turn, OpenCodeTurn::Started) => {
                EventOutcome::Finished(TurnStatus::Completed)
            }
            _ => EventOutcome::Ignore,
        }
    }

    fn format_command(value: &Value) -> String {
        match value {
            Value::Array(parts) => parts
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" "),
            Value::String(command) => command.clone(),
            _ => "command".to_owned(),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use serde_json::json;

        #[test]
        fn codex_event_output_is_scoped_to_the_requested_thread() {
            let event = CodexEvent {
                project_path: "/workspace".to_owned(),
                method: "item/agentMessage/delta".to_owned(),
                params: json!({ "threadId": "thread-1", "delta": "hello" }),
                request_id: None,
            };
            assert_eq!(
                codex(&event, "thread-1"),
                EventOutcome::Output("hello".into())
            );
            assert_eq!(codex(&event, "thread-2"), EventOutcome::Ignore);
        }

        #[test]
        fn opencode_completion_and_streamed_text_are_recognized() {
            let delta = OpenCodeEvent {
                project_path: "/workspace".to_owned(),
                event_type: "session.text.delta".to_owned(),
                data: json!({ "sessionID": "ses_1", "delta": "hello" }),
                id: None,
                created: None,
                location: None,
            };
            assert_eq!(
                opencode(&delta, "ses_1", OpenCodeTurn::AwaitingStart),
                EventOutcome::Output("hello".into())
            );
            let complete = OpenCodeEvent {
                event_type: "session.idle".to_owned(),
                data: json!({ "sessionID": "ses_1" }),
                ..delta
            };
            assert_eq!(
                opencode(&complete, "ses_1", OpenCodeTurn::AwaitingStart),
                EventOutcome::Ignore
            );
            assert_eq!(
                opencode(&complete, "ses_1", OpenCodeTurn::Started),
                EventOutcome::Finished(TurnStatus::Completed)
            );
        }

        #[test]
        fn antigravity_cancellation_only_interrupts_its_own_session() {
            let event = AntigravityEvent {
                project_path: "/workspace".into(),
                method: "antigravity/turnCompleted".into(),
                session_id: Some("session-1".into()),
                params: json!({"stopReason": "cancelled"}),
            };
            assert_eq!(antigravity(&event, "session-2"), EventOutcome::Ignore);
            assert_eq!(
                antigravity(&event, "session-1"),
                EventOutcome::Finished(TurnStatus::Interrupted)
            );
        }

        #[test]
        fn command_format_supports_argv_and_plain_strings() {
            assert_eq!(format_command(&json!(["cargo", "test"])), "cargo test");
            assert_eq!(format_command(&json!("cargo test")), "cargo test");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_terminal_commands_and_provider_selection() {
        let cli = Cli::try_parse_from([
            "caelum",
            "run",
            "Fix the bug",
            "--provider",
            "opencode",
            "--session",
            "ses_123",
        ])
        .unwrap();
        assert_eq!(cli.provider, ProviderKind::Opencode);
        assert!(matches!(
            cli.command,
            Some(CommandKind::Run { session: Some(id), .. }) if id == "ses_123"
        ));
    }

    #[test]
    fn parses_a_project_to_open_in_the_desktop() {
        let cli = Cli::try_parse_from(["caelum", "/workspace/project"]).unwrap();
        assert!(cli.command.is_none());
        assert_eq!(cli.project, Some(PathBuf::from("/workspace/project")));
    }
}
