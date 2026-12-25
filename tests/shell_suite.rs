//! End-to-end Owner and stdio tests. The scripted peer is not an installed agent.
#![cfg(target_os = "linux")]
#[path = "control_support.rs"]
pub mod support;

use deskdive::{
    config::AppConfig,
    control::{CommandOrigin, CommandOutcome, ControlHandle, SessionResetReason, SessionState},
    daemon::{
        DaemonIpc, DaemonServer, IpcRequest, IpcResponse, LocalIpcClient, ShellRequest,
        ShellStatus, spawn_ipc_listeners,
    },
    desktop::{InputKind, MouseButton},
    host::{ClientId, ExternalHost, ExternalReply, ExternalRequest, RequestId, RequestState},
    overlay::FakeOverlay,
    session_events::{SessionEventStream, SessionFact},
    telemetry::JsonlLedger,
};
use serde_json::{Value, json};
use std::{
    fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command, sync::Arc, time::Duration,
};
use support::Harness;
use tokio::time::{sleep, timeout};
use uuid::Uuid;

// Give real built-in resolution a private PATH, cwd and config tree without
// changing process-global state in the test runner.
fn isolated(test: &str) -> Option<PathBuf> {
    const ROOT: &str = "DESKDIVE_SHELL_FIXTURE_ROOT";
    if let Some(path) = std::env::var_os(ROOT) {
        return Some(path.into());
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let out = Command::new(std::env::current_exe().unwrap())
        .current_dir(root)
        .env_clear()
        .env(ROOT, root)
        .env("TMPDIR", std::env::temp_dir())
        .env("HOME", root)
        .env("PATH", format!("{}:/usr/bin:/bin", root.display()))
        .env("OPENAI_API_KEY", "private")
        .env("DESKDIVE_SHELL_RUN_ID", "stale")
        .env("CODEX_THREAD_ID", "parent")
        .env("OPENCODE_AUTH_CONTENT", "private")
        .env("DSH_PERMISSION_MODE", "parent")
        .args(["--exact", test, "--test-threads=1", "-q"])
        .output()
        .unwrap();
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
        "{out:?}"
    );
    None
}

fn scenario(case: Value) {
    fs::write("case.json", case.to_string()).unwrap();
}

struct Fixture {
    dir: tempfile::TempDir,
    io: Arc<Harness>,
    server: DaemonServer,
    ipc: LocalIpcClient,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
}

impl Fixture {
    async fn agent(kind: &str, desktop: &str, case: Value) -> Self {
        let name = match kind {
            "kiro" => "kiro-cli",
            "cursor" => "cursor-agent",
            _ => kind,
        };
        fs::copy(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/shell/adversarial.py"
            ),
            name,
        )
        .unwrap();
        fs::set_permissions(name, fs::Permissions::from_mode(0o700)).unwrap();
        scenario(case);
        Self::launch(kind, desktop, 10).await
    }

    async fn new(desktop: &str, seconds: u64) -> Self {
        Self::launch("custom", desktop, seconds).await
    }

    async fn launch(kind: &str, desktop: &str, seconds: u64) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("s")
            .rand_bytes(5)
            .tempdir()
            .unwrap();
        let home = dir.path();
        let endpoint = deskdive::runtime_scope::RuntimePaths::resolve()
            .unwrap()
            .endpoint
            .clone();
        let config = home.join("config.toml");
        let script = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/shell/foreground.py"
        );
        let binary = env!("CARGO_BIN_EXE_deskdive");
        let args = serde_json::json!(["-B", script, home, binary]);
        let custom = if kind == "custom" {
            format!("transport = 'acp'\nexecutable = '/usr/bin/python3'\nargv = {args}")
        } else {
            String::new()
        };
        let source = format!(
            r#"version = 1
[routing]
prompt_target = "agent_shell"
[session_events]
enabled = true
[shell]
selected = "peer"
timeout_secs = {seconds}
[shells.peer]
kind = "{kind}"
desktop = "{desktop}"
{custom}
"#
        );
        let app = AppConfig::from_toml_str(&source).unwrap();
        assert_eq!(app.routing.iter().count(), 5);
        assert_eq!(
            AppConfig::from_toml_str(&toml::to_string(&app).unwrap()).unwrap(),
            app
        );
        fs::write(&config, &source).unwrap();
        fs::write(home.join("invalid.toml"), "invalid [").unwrap();
        let io = Arc::new(Harness::default());
        let control = io.start_with_config((&app).into()).await;
        let server = DaemonServer::new(
            control,
            Arc::new(FakeOverlay::new()),
            config,
            &app,
            JsonlLedger::new(home.join("ledger")).unwrap(),
        )
        .unwrap();
        let task = spawn_ipc_listeners(&endpoint, server.clone()).unwrap();
        let ipc = LocalIpcClient::new(endpoint);
        let IpcResponse::Status(current) = ipc.status().await.unwrap() else {
            panic!()
        };
        assert!(current.shell_v1 && current.controller_v1);
        assert_eq!(current.shell.unwrap().selected.as_deref(), Some("peer"));
        let IpcResponse::Status(legacy) = ipc.request(IpcRequest::Status).await.unwrap() else {
            panic!()
        };
        assert!(!legacy.shell_v1 && !legacy.controller_v1 && legacy.shell.is_none());
        Self {
            dir,
            io,
            server,
            ipc,
            task,
        }
    }

    fn owner(&self) -> &ControlHandle {
        self.server.control()
    }

    async fn send(&self, request: ShellRequest) -> IpcResponse {
        self.ipc.request(IpcRequest::Shell(request)).await.unwrap()
    }

    async fn shell_status(&self) -> ShellStatus {
        let IpcResponse::Status(status) = self.ipc.status().await.unwrap() else {
            panic!("missing shell status")
        };
        status.shell.unwrap()
    }

    async fn start(&self, prompt: &str) -> Uuid {
        let request_id = Uuid::new_v4();
        assert_eq!(
            self.send(ShellRequest::Start {
                request_id,
                prompt: prompt.into()
            })
            .await,
            IpcResponse::Accepted
        );
        request_id
    }

    fn check_peer(&self) {
        if let Some(root) = std::env::var_os("DESKDIVE_SHELL_FIXTURE_ROOT")
            && let Ok(reason) = fs::read_to_string(PathBuf::from(root).join("failure"))
        {
            panic!("{reason}");
        }
        if let Ok(reason) = fs::read_to_string(self.dir.path().join("failure")) {
            panic!("{reason}");
        }
    }

    async fn wait_file(&self, name: &str) {
        timeout(Duration::from_secs(8), async {
            while !self.dir.path().join(name).exists() {
                self.check_peer();
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("missing {name}"));
    }

    async fn read(&self, request_id: Uuid) -> (CommandOutcome, Option<String>, Option<String>) {
        timeout(Duration::from_secs(10), async {
            loop {
                self.check_peer();
                match self.send(ShellRequest::Read { request_id }).await {
                    IpcResponse::Shell {
                        outcome: Some(outcome),
                        text,
                        error,
                    } => return (outcome, text, error),
                    IpcResponse::Shell { outcome: None, .. } => {
                        sleep(Duration::from_millis(10)).await
                    }
                    response => panic!("Unexpected reply {response:?}"),
                }
            }
        })
        .await
        .unwrap()
    }

    async fn close(self) {
        self.check_peer();
        self.owner().stop().await.unwrap();
        self.server.cancellation_token().cancel();
        self.task.await.unwrap().unwrap();
    }
}

#[tokio::test]
async fn c6_12_to_14_record_stdout_reply_and_stderr_boundaries() {
    let Some(_) = isolated("c6_12_to_14_record_stdout_reply_and_stderr_boundaries") else {
        return;
    };
    for mode in ["exact", "stdout", "record", "malformed", "utf8", "stderr"] {
        let f = Fixture::agent("opencode", "off", json!({"boundary":mode})).await;
        let result = f.read(f.start(mode).await).await;
        match mode {
            "exact" => assert_eq!(
                result,
                (CommandOutcome::Completed, Some("fresh".into()), None)
            ),
            "stderr" => assert_eq!(
                result,
                (CommandOutcome::Completed, Some("x".repeat(32767)), None)
            ),
            _ => assert_eq!(
                result,
                (
                    CommandOutcome::Failed,
                    None,
                    Some("shell_protocol_error".into())
                ),
                "{mode}"
            ),
        }
        f.close().await;
    }
}

#[tokio::test]
async fn c6_72_oversized_replay_never_reaches_prompt() {
    let Some(_) = isolated("c6_72_oversized_replay_never_reaches_prompt") else {
        return;
    };
    for (mode, code) in [
        ("aggregate", "shell_resume_limit"),
        ("oversized", "shell_protocol_error"),
    ] {
        let f = Fixture::agent(
            "agy",
            "off",
            json!({"caps":{"loadSession":true},"replay":mode}),
        )
        .await;
        assert_eq!(
            f.read(f.start("first").await).await.1.as_deref(),
            Some("fresh reply")
        );
        assert_eq!(
            f.read(f.start("second").await).await,
            (CommandOutcome::Failed, None, Some(code.into()))
        );
        assert_eq!(fs::read_to_string("prompts").unwrap(), "first\n");
        fs::remove_file("prompts").unwrap();
        f.close().await;
    }
}

#[tokio::test]
async fn descendants_holding_shell_stdout_cannot_delay_exit_or_input_release() {
    for mode in ["blocked", "retained"] {
        let f = Fixture::new("off", 10).await;
        let id = f.start(mode).await;
        f.wait_file("spawned").await;
        let pids = fs::read_to_string(f.dir.path().join("pids")).unwrap();
        let (leader, child) = pids.split_once(' ').unwrap();
        let expected = if mode == "blocked" {
            let stdout = |pid: &str| fs::read_link(format!("/proc/{pid}/fd/1")).unwrap();
            assert_eq!(stdout(leader), stdout(child));
            assert_eq!(
                f.send(ShellRequest::Cancel { request_id: id }).await,
                IpcResponse::Accepted
            );
            assert!(f.io.trace.lock().unwrap().contains(&"release"));
            "shell_interrupted"
        } else {
            "shell_exited"
        };
        let (_, text, error) = timeout(Duration::from_secs(2), f.read(id)).await.unwrap();
        assert_eq!((text, error.as_deref()), (None, Some(expected)));
        assert_eq!(f.owner().status().await.unwrap().state, SessionState::Ready);
        timeout(Duration::from_secs(2), async {
            // Only init can reap the orphan. It must have exited and closed
            // its descriptors, while the supervisor must reap the leader.
            while fs::metadata(format!("/proc/{leader}")).is_ok()
                || fs::read_to_string(format!("/proc/{child}/stat"))
                    .is_ok_and(|s| !s.contains(") Z "))
            {
                sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        f.close().await;
    }
}

#[tokio::test]
async fn tier_b_grok_requires_a_standard_completion() {
    let Some(_) = isolated("tier_b_grok_requires_a_standard_completion") else {
        return;
    };
    let f = Fixture::agent("grok", "off", json!({"stop":"done"})).await;
    assert_eq!(
        f.read(f.start("one").await).await,
        (
            CommandOutcome::Failed,
            None,
            Some("shell_protocol_unsupported".into())
        )
    );
    f.close().await;
}

#[tokio::test]
async fn c6_71_continuation_is_negotiated_per_process() {
    let Some(_) = isolated("c6_71_continuation_is_negotiated_per_process") else {
        return;
    };
    for (kind, caps, second) in [
        (
            "dsh",
            json!({"sessionCapabilities":{"resume":{}},"loadSession":true}),
            "session/resume",
        ),
        (
            "opencode",
            json!({"sessionCapabilities":{"resume":{}}}),
            "session/resume",
        ),
        ("agy", json!({}), "session/new"),
        (
            "qwen",
            json!({"sessionCapabilities":{"resume":false},"loadSession":false}),
            "session/new",
        ),
    ] {
        let f = Fixture::agent(kind, "off", json!({"caps":caps})).await;
        for prompt in ["first", "next"] {
            assert_eq!(
                f.read(f.start(prompt).await).await.1.as_deref(),
                Some("fresh reply")
            );
        }
        assert_eq!(
            fs::read_to_string("methods").unwrap(),
            format!("session/new\n{second}\n")
        );
        assert_eq!(fs::read_to_string("prompts").unwrap(), "first\nnext\n");
        fs::remove_file("methods").unwrap();
        fs::remove_file("prompts").unwrap();
        f.close().await;
    }

    let f = Fixture::agent(
        "dsh",
        "off",
        json!({"caps":{"sessionCapabilities":{"resume":{}}}}),
    )
    .await;
    assert_eq!(f.read(f.start("first").await).await.2, None);
    scenario(json!({"unavailable":true}));
    let (_, text, code) = f.read(f.start("next").await).await;
    assert_eq!(
        (text, code.as_deref()),
        (None, Some("shell_resume_unavailable"))
    );
    assert_eq!(fs::read_to_string("prompts").unwrap(), "first\n");
    f.close().await;
}

#[tokio::test]
async fn c6_72_load_suppresses_replay_and_excludes_gemini_042() {
    let Some(_) = isolated("c6_72_load_suppresses_replay_and_excludes_gemini_042") else {
        return;
    };
    for (kind, version, second) in [
        ("gemini", "0.42.0", "session/new"),
        ("gemini", "0.68.0", "session/load"),
        ("agy", "1.0.0", "session/load"),
    ] {
        let f = Fixture::agent(
            kind,
            "off",
            json!({"version":version,"caps":{"loadSession":true}}),
        )
        .await;
        for prompt in ["one", "two"] {
            assert_eq!(
                f.read(f.start(prompt).await).await,
                (CommandOutcome::Completed, Some("fresh reply".into()), None),
                "{kind} {version}"
            );
        }
        assert_eq!(
            fs::read_to_string("methods").unwrap(),
            format!("session/new\n{second}\n")
        );
        assert_eq!(fs::read_to_string("prompts").unwrap(), "one\ntwo\n");
        fs::remove_file("methods").unwrap();
        fs::remove_file("prompts").unwrap();
        f.close().await;
    }
}

#[tokio::test]
async fn c6_73_permission_on_setup_prompt_and_both_sides_of_end_turn() {
    for stage in ["setup", "prompt", "terminal"] {
        let f = Fixture::new("off", 10).await;
        if stage == "setup" {
            fs::write(f.dir.path().join("permission-setup"), "").unwrap();
        }
        let id = f.start(&format!("permission-{stage}")).await;
        assert_eq!(
            f.read(id).await,
            (
                CommandOutcome::Failed,
                None,
                Some("shell_approval_required".into())
            ),
            "{stage}"
        );
        f.wait_file("cancelled").await;
        assert_eq!(f.dir.path().join("submitted").exists(), stage != "setup");
        assert_eq!(
            f.shell_status().await.error.as_deref(),
            Some("shell_approval_required")
        );
        assert!(f.io.applied.lock().unwrap().is_empty());
        f.close().await;
    }
}

#[tokio::test]
async fn c6_73_permission_in_response_to_operator_cancel_still_gets_cancelled() {
    let f = Fixture::new("off", 10).await;
    let id = f.start("permission-cancel").await;
    f.wait_file("submitted").await;
    assert_eq!(
        f.send(ShellRequest::Cancel { request_id: id }).await,
        IpcResponse::Accepted
    );
    assert!(f.io.trace.lock().unwrap().contains(&"release"));
    f.wait_file("cancelled").await;
    // Owner had already closed this turn on operator cancellation.
    assert_eq!(
        f.read(id).await,
        (
            CommandOutcome::Cancelled,
            None,
            Some("shell_interrupted".into())
        )
    );
    f.close().await;
}

#[tokio::test]
async fn c6_74_authentication_and_model_failures() {
    let Some(_) = isolated("c6_74_authentication_and_model_failures") else {
        return;
    };
    let login = "shell_login_required";
    let protocol = "shell_protocol_error";
    for (kind, error, expected) in [
        (
            "opencode",
            json!({"code":-32000,"message":"Authentication required"}),
            login,
        ),
        (
            "kiro",
            json!({"code":-32000,"data":{"errorType":"ModelUnavailable"}}),
            protocol,
        ),
        (
            "kiro",
            json!({"code":-32000,"data":{"errorType":"RequestError","retryErrorType":"MaxTokensExceeded"}}),
            protocol,
        ),
        (
            "kiro",
            json!({"code":-32000,"retryErrorType":"AuthenticationRequired"}),
            login,
        ),
        (
            "agy",
            json!({"code":-32603,"message":"Failed to refresh OAuth token"}),
            login,
        ),
    ] {
        let f = Fixture::agent(kind, "off", json!({"error":error})).await;
        let (_, text, code) = f.read(f.start("private").await).await;
        assert_eq!(code.as_deref(), Some(expected), "{kind}: {error}");
        assert_eq!(text, None);
        assert_eq!(f.shell_status().await.attachment, "not_required");
        f.close().await;
    }
    let f = Fixture::agent("agy", "off", json!({"stderr":"OAuth refresh failed"})).await;
    assert_eq!(
        f.read(f.start("private").await).await.2.as_deref(),
        Some(login)
    );
    f.close().await;
}

#[tokio::test]
async fn private_correlated_reply_single_flight_and_continuation() {
    let f = Fixture::new("off", 10).await;
    assert_eq!(
        f.send(ShellRequest::Select {
            profile: "peer".into()
        })
        .await,
        IpcResponse::Accepted
    );
    for origin in [
        CommandOrigin::Model,
        CommandOrigin::Mcp,
        CommandOrigin::Companion,
        CommandOrigin::ProvisionalSpeech,
    ] {
        assert!(
            f.owner()
                .command_with_origin(origin, "unauthorized".into())
                .await
                .is_err()
        );
    }
    let id = f.start("ok").await;
    assert!(
        matches!(f.send(ShellRequest::Start { request_id:id,prompt:"duplicate".into() }).await,IpcResponse::Error {code,..} if code=="shell_busy")
    );
    assert!(matches!(
        f.send(ShellRequest::Read {
            request_id: Uuid::new_v4()
        })
        .await,
        IpcResponse::Error { .. }
    ));
    assert_eq!(
        f.read(id).await,
        (CommandOutcome::Completed, Some("first reply".into()), None)
    );
    assert_eq!(f.read(id).await.1.as_deref(), Some("first reply"));
    let status = serde_json::to_string(&f.ipc.status().await.unwrap()).unwrap();
    for private in ["first reply", "private-handle", &id.to_string()] {
        assert!(!status.contains(private));
    }
    let next = f.start("next").await;
    assert_eq!(f.read(next).await.1.as_deref(), Some("continued"));
    assert!(matches!(
        f.send(ShellRequest::Read { request_id: id }).await,
        IpcResponse::Error { .. }
    ));
    assert_eq!(
        f.send(ShellRequest::NewSession).await,
        IpcResponse::Accepted
    );
    assert_eq!(
        f.read(f.start("fresh").await).await.1.as_deref(),
        Some("first reply")
    );
    assert!(f.io.brains.lock().unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(f.dir.path().join("submitted")).unwrap(),
        "ok\nnext\nfresh\n"
    );
    f.close().await;
}

#[tokio::test]
async fn c6_75_missing_callback_or_cached_catalog_never_binds() {
    for cached in [false, true] {
        let f = Fixture::new("required", 10).await;
        fs::write(f.dir.path().join("ignore-server"), "").unwrap();
        if cached {
            fs::write(f.dir.path().join("cached"), "").unwrap();
        }
        let id = f.start("pending").await;
        f.wait_file("pending").await;
        assert_eq!(f.shell_status().await.attachment, "pending_attach");
        assert!(f.owner().status().await.unwrap().grant_owner.is_none());
        fs::write(f.dir.path().join("finish"), "").unwrap();
        assert_eq!(
            f.read(id).await,
            (
                CommandOutcome::Failed,
                None,
                Some("shell_mcp_missing".into())
            )
        );
        assert_eq!(f.shell_status().await.attachment, "timed_out");
        assert!(f.io.applied.lock().unwrap().is_empty());
        f.close().await;
    }
}

#[tokio::test]
async fn c6_75_cline_3075_ignores_servers_and_requires_desktop_off() {
    let Some(_) = isolated("c6_75_cline_3075_ignores_servers_and_requires_desktop_off") else {
        return;
    };
    assert!(
        AppConfig::from_toml_str("version=1\n[shells.peer]\nkind='cline'\ndesktop='required'")
            .is_err()
    );
    let f = Fixture::agent("cline", "off", json!({"version":"3.0.75"})).await;
    assert_eq!(
        f.read(f.start("no callback").await).await.1.as_deref(),
        Some("fresh reply")
    );
    assert_eq!(f.shell_status().await.attachment, "not_required");
    f.close().await;
}

#[tokio::test]
async fn c6_76_codex_overrides_never_mutate_config_or_retry() {
    let Some(root) = isolated("c6_76_codex_overrides_never_mutate_config_or_retry") else {
        return;
    };
    let config = root.join(".codex/config.toml");
    fs::create_dir(config.parent().unwrap()).unwrap();
    let exe = std::env::current_exe().unwrap();
    let managed = format!(
        "# user settings\n[mcp_servers.deskdive]\ncommand = '{}'\nargs = ['mcp']\n",
        exe.display()
    );
    for (mode, raw, code) in [
        (
            "custom",
            "[mcp_servers.deskdive]\ncommand = 'wrapper'\nargs = ['mcp']\n",
            "shell_attach_failed",
        ),
        ("missing", managed.as_str(), "shell_mcp_missing"),
        ("deprecated", managed.as_str(), "shell_exited"),
    ] {
        fs::write(&config, raw).unwrap();
        let f = Fixture::agent("codex", "required", json!({})).await;
        scenario(json!({"mode":mode,"home":f.dir.path(),"binary":env!("CARGO_BIN_EXE_deskdive")}));
        let (_, text, error) = f.read(f.start(mode).await).await;
        assert_eq!((text, error.as_deref()), (None, Some(code)), "{mode}");
        assert_ne!(f.shell_status().await.attachment, "bound");
        assert_eq!(fs::read_to_string(&config).unwrap(), raw);
        if mode == "custom" {
            assert!(!root.join("overrides").exists());
            assert!(!root.join("prompts").exists());
        }
        f.close().await;
    }
    assert_eq!(
        fs::read_to_string("prompts").unwrap(),
        "missing\ndeprecated\n"
    );
    let mut env_vars = vec![
        "DESKDIVE_IPC_ENDPOINT",
        "DESKDIVE_IPC_INSTANCE",
        "DESKDIVE_SHELL_RUN_ID",
        "DESKDIVE_SHELL_SESSION_ID",
    ];
    if cfg!(target_os = "linux") {
        env_vars.extend([
            "WAYLAND_DISPLAY",
            "DISPLAY",
            "XAUTHORITY",
            "XDG_RUNTIME_DIR",
            "XDG_SESSION_TYPE",
            "XDG_CURRENT_DESKTOP",
            "HYPRLAND_INSTANCE_SIGNATURE",
            "DBUS_SESSION_BUS_ADDRESS",
            "DESKDIVE_SESSION",
        ]);
    }
    let overrides = fs::read_to_string("overrides").unwrap();
    assert_eq!(overrides.lines().count(), 2);
    for line in overrides.lines() {
        let parsed: toml::Value = toml::from_str(line).unwrap();
        let server = serde_json::to_value(&parsed["mcp_servers"]["deskdive"]).unwrap();
        assert_eq!(
            server,
            json!({
                "command":exe, "args":["mcp","--attach-only"],"required":true,
                "env_vars":env_vars,
                "startup_readiness":"connection"
            })
        );
    }
}

#[tokio::test]
async fn c6_77_begin_turn_legacy_submits_refresh_and_retirement_share_one_origin() {
    let f = Fixture::new("required", 10).await;
    let id = f.start("legacy").await;
    let (outcome, text, error) = f.read(id).await;
    assert_eq!(error, None);
    assert!(matches!(
        outcome,
        CommandOutcome::Completed | CommandOutcome::AppliedUnverified | CommandOutcome::Planned
    ));
    assert_eq!(text.as_deref(), Some("first reply"));
    let status = f.owner().status().await.unwrap();
    assert_eq!(status.state, SessionState::Ready);
    assert_eq!(status.pause_cause, None);
    assert_eq!(status.grant_owner, None);
    assert!(f.dir.path().join("finished").exists());
    assert_eq!(f.shell_status().await.attachment, "retired");
    assert_eq!(f.io.applied.lock().unwrap().len(), 2);
    let events = f.owner().session_events().await.unwrap().read_after(0);
    let mut opened = None;
    let mut closed = None;
    for event in &events {
        match &event.fact {
            SessionFact::TurnOpened { origin, .. } => assert!(opened.replace(origin).is_none()),
            SessionFact::TurnClosed { origin, .. } => assert!(closed.replace(origin).is_none()),
            SessionFact::Intervention { .. } => panic!("normal retirement interrupted the session"),
            _ => {}
        }
    }
    assert!(opened.is_some());
    assert_eq!(opened, closed);
    assert!(f.io.brains.lock().unwrap().is_empty());
    f.close().await;
}

#[tokio::test]
async fn c6_78_resume_requires_same_cwd_and_a_fresh_binding_even_for_a_reused_id() {
    let Some(root) =
        isolated("c6_78_resume_requires_same_cwd_and_a_fresh_binding_even_for_a_reused_id")
    else {
        return;
    };
    let f = Fixture::new("required", 10).await;
    let file = |name: &str| fs::read_to_string(f.dir.path().join(name)).unwrap();
    assert_eq!(
        f.read(f.start("first").await).await.1.as_deref(),
        Some("first reply")
    );
    let old_client = file("client");
    // Only the isolated child changes its cwd.
    std::env::set_current_dir(f.dir.path()).unwrap();
    assert!(matches!(f.send(ShellRequest::Start {
        request_id: Uuid::new_v4(), prompt: "changed".into(),
    }).await, IpcResponse::Error {code,..} if code == "shell_resume_unavailable"));
    std::env::set_current_dir(&root).unwrap();
    assert_eq!(file("opened"), "session/new\n");
    // Model a focus change between tasks. Three moves on an unchanging
    // desktop would correctly trip Owner's no-progress guard.
    f.io.window.store(1, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(
        f.read(f.start("second").await).await.1.as_deref(),
        Some("continued")
    );
    assert_ne!(file("client"), old_client);
    assert_eq!(file("stale-denied"), "denied\n");
    let second_client = file("client");
    assert_eq!(
        f.send(ShellRequest::NewSession).await,
        IpcResponse::Accepted
    );
    // The fixture deliberately returns the original provider ID on session/new.
    assert_eq!(
        f.read(f.start("new").await).await.1.as_deref(),
        Some("first reply")
    );
    assert_ne!(file("client"), second_client);
    assert_eq!(file("stale-denied"), "denied\ndenied\n");
    fs::write(f.dir.path().join("interrupt-resume"), "").unwrap();
    let id = f.start("interrupted").await;
    f.wait_file("resuming").await;
    assert_eq!(
        f.send(ShellRequest::Cancel { request_id: id }).await,
        IpcResponse::Accepted
    );
    assert_eq!(
        f.read(id).await,
        (
            CommandOutcome::Cancelled,
            None,
            Some("shell_interrupted".into())
        )
    );
    f.wait_file("resume-cancelled").await;
    assert_eq!(
        file("opened"),
        "session/new\nsession/resume\nsession/new\nsession/resume\n"
    );
    assert_eq!(file("submitted"), "first\nsecond\nnew\n");
    assert_eq!(f.io.applied.lock().unwrap().len(), 3);
    f.close().await;
}

#[tokio::test]
async fn failed_turn_keeps_landed_receipt_and_no_replay() {
    for (prompt, code) in [
        ("fail", "shell_exited"),
        ("permission", "shell_approval_required"),
    ] {
        let f = Fixture::new("required", 10).await;
        let id = f.start(prompt).await;
        let (_, text, error) = f.read(id).await;
        assert_eq!(error.as_deref(), Some(code));
        assert!(text.is_none());
        if prompt == "permission" {
            f.wait_file("cancelled").await;
        }
        let client = ClientId(
            fs::read_to_string(f.dir.path().join("client"))
                .unwrap()
                .parse()
                .unwrap(),
        );
        let result = f
            .server
            .host()
            .request(ExternalRequest::GetResult {
                client,
                request_id: RequestId(3),
            })
            .await
            .unwrap();
        let ExternalReply::Result(RequestState::Submitted(receipt)) = result else {
            panic!("{result:?}")
        };
        assert!(matches!(
            receipt.outcome,
            deskdive::host::SubmissionOutcome::Applied { .. }
        ));
        assert!(receipt.observation.is_none());
        assert!(
            f.server
                .host()
                .request(ExternalRequest::BeginTurn {
                    client,
                    request_id: RequestId(7)
                })
                .await
                .is_err()
        );
        assert_eq!(f.io.applied.lock().unwrap().len(), 1);
        assert_eq!(
            fs::read_to_string(f.dir.path().join("submitted"))
                .unwrap()
                .trim(),
            prompt
        );
        assert_eq!(f.owner().status().await.unwrap().pause_cause, None);
        f.close().await;
    }
}

#[tokio::test]
async fn lost_controller_without_active_input_interrupts_without_a_takeover() {
    let f = Fixture::new("required", 10).await;
    let id = f.start("lost").await;
    assert_eq!(f.read(id).await.2.as_deref(), Some("shell_interrupted"));
    assert_eq!(f.owner().status().await.unwrap().pause_cause, None);
    f.close().await;
}

#[tokio::test]
async fn explicit_interruptions_release_input_and_pointer_does_not_cancel_a_conversation() {
    for action in ["cancel", "pause", "escape", "stop", "reset"] {
        let f = Fixture::new("off", 10).await;
        let id = f.start("wait").await;
        f.wait_file("submitted").await;
        f.io.physical(InputKind::Motion { dx: 100., dy: 80. });
        f.io.physical(InputKind::Button {
            button: MouseButton::Left,
            pressed: true,
            on_overlay: false,
        });
        let status = f.owner().status().await.unwrap();
        assert_eq!(status.state, SessionState::Running);
        assert_eq!(status.grant_owner, None);
        assert!(matches!(
            f.send(ShellRequest::Cancel {
                request_id: Uuid::new_v4()
            })
            .await,
            IpcResponse::Error { .. }
        ));
        let escape = || {
            f.io.physical(InputKind::Key {
                key: "Escape".into(),
                pressed: true,
            })
        };
        match action {
            "cancel" => assert_eq!(
                f.send(ShellRequest::Cancel { request_id: id }).await,
                IpcResponse::Accepted
            ),
            "pause" => f.owner().pause().await.unwrap(),
            "escape" => {
                escape();
                assert_eq!(
                    f.owner().status().await.unwrap().state,
                    SessionState::Paused
                );
                f.io.physical(InputKind::Key {
                    key: "Escape".into(),
                    pressed: false,
                });
                escape();
            }
            "stop" => f.owner().stop().await.unwrap(),
            _ => {
                f.owner()
                    .reset_session(SessionResetReason::UserRequested)
                    .await
                    .unwrap();
            }
        }
        let status = f.owner().status().await.unwrap();
        assert!(f.io.trace.lock().unwrap().contains(&"release"));
        if action == "reset" {
            assert!(matches!(
                f.send(ShellRequest::Read { request_id: id }).await,
                IpcResponse::Error { .. }
            ));
        } else {
            let (outcome, text, error) = f.read(id).await;
            assert_eq!(error.as_deref(), Some("shell_interrupted"));
            assert!(text.is_none());
            let stopped = matches!(action, "stop" | "escape");
            assert_eq!(
                outcome,
                // First Escape has already closed the Turn. The second stops
                // the Session without closing it a second time.
                if action == "stop" {
                    CommandOutcome::Stopped
                } else {
                    CommandOutcome::Cancelled
                }
            );
            assert_eq!(
                status.state,
                if stopped {
                    SessionState::Terminated
                } else if action == "pause" {
                    SessionState::Paused
                } else {
                    SessionState::Ready
                }
            );
        }
        f.close().await;
    }
}

#[tokio::test]
async fn deadline_is_independent_of_brain_and_ipc() {
    let f = Fixture::new("off", 1).await;
    let id = f.start("wait").await;
    assert_eq!(
        f.read(id).await,
        (CommandOutcome::Failed, None, Some("shell_timeout".into()))
    );
    assert_eq!(
        fs::read_to_string(f.dir.path().join("submitted")).unwrap(),
        "wait\n"
    );
    assert_eq!(f.owner().status().await.unwrap().grant_owner, None);
    f.close().await;
}

#[tokio::test]
async fn finish_keeps_the_shell_turn_open_and_a_dry_run_stays_planned() {
    use deskdive::control::ExecutionMode;
    let f = Fixture::new("required", 10).await;
    f.owner()
        .set_execution_mode(ExecutionMode::DryRun)
        .await
        .unwrap();
    let id = f.start("wait").await;
    f.wait_file("finished").await;
    let status = f.owner().status().await.unwrap();
    assert_eq!(
        (status.state, status.grant_owner),
        (SessionState::Running, None)
    );
    assert!(matches!(
        f.send(ShellRequest::Read { request_id: id }).await,
        IpcResponse::Shell { outcome: None, .. }
    ));
    assert!(f.io.applied.lock().unwrap().is_empty());
    f.close().await;

    let f = Fixture::new("required", 10).await;
    f.owner()
        .set_execution_mode(ExecutionMode::DryRun)
        .await
        .unwrap();
    let id = f.start("ok").await;
    assert_eq!(f.read(id).await.0, CommandOutcome::Planned);
    assert!(f.io.applied.lock().unwrap().is_empty());
    f.close().await;
}

#[tokio::test]
async fn uncertain_speech_and_continuous_audio_never_open_either_destination() {
    use deskdive::{
        control::{ControlRuntime, TranscriptEntry},
        models::{ModelBundle, NoopDecider, SpeechEvent},
    };
    let app = AppConfig::from_toml_str(
        r#"
        version=1
        [routing]
        prompt_target="agent_shell"
        [shell]
        selected="echo"
        [shells.echo]
        kind="custom"
        executable="/usr/bin/cat"
        transport="text"
        desktop="off"
        [session_events]
        enabled=true
    "#,
    )
    .unwrap();
    let mic = support::Recorder::listening(true);
    let io = &mic.io;
    let (tx, mut ignored) = tokio::sync::mpsc::unbounded_channel();
    let owner = ControlHandle::start_with_runtime(
        (&app).into(),
        io.clone(),
        mic.clone(),
        Some(io.clone()),
        ModelBundle {
            decider: Arc::new(NoopDecider),
            speech: mic.clone(),
            brain: io.clone(),
            motor: io.clone(),
            verify: io.clone(),
            capabilities: io.capabilities,
        },
        ControlRuntime {
            transcript: Some(Arc::new(move |entry| {
                if let TranscriptEntry::Ignored { reason, .. } = entry {
                    let _ = tx.send(reason);
                }
            })),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    for _ in 0..8 {
        mic.recognition
            .push(Ok(SpeechEvent::Audio(vec![2400; 1600])));
    }
    mic.recognition
        .push(Ok(SpeechEvent::Final("a conversation".into())));
    assert_eq!(
        timeout(Duration::from_secs(2), ignored.recv())
            .await
            .unwrap(),
        Some("not_addressed")
    );
    let status = owner.status().await.unwrap();
    assert_eq!(
        (status.state, status.grant_owner),
        (SessionState::Listening, None)
    );
    assert!(io.brains.lock().unwrap().is_empty());
    assert!(
        !owner
            .session_events()
            .await
            .unwrap()
            .read_after(0)
            .iter()
            .any(|e| matches!(e.fact, SessionFact::TurnOpened { .. }))
    );
    owner.stop().await.unwrap();
}
