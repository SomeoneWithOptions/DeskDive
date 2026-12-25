use super::*;
use crate::{
    connect::descriptor::{AttachmentTiming, ShellKind},
    control::ExecutionEpoch,
};
use serde_json::{Value, json};
use std::path::Path;

fn invocation(cwd: &Path, desktop: bool) -> ShellRun {
    let run_id = Uuid::new_v4();
    let session_id = Uuid::new_v4().to_string();
    ShellRun {
        profile: ShellProfileId("example".into()),
        origin: ProposalOrigin {
            session_id: session_id.clone(),
            epoch: ExecutionEpoch(1),
            generation_id: 1,
            turn_id: 1,
        },
        surface: SurfaceBindingRef {
            surface_id: 1,
            binding_generation: 1,
        },
        run_id,
        cwd: cwd.to_owned(),
        prompt: "one prompt".into(),
        resume: None,
        mcp: desktop.then(|| McpBinding {
            executable: std::env::current_exe().unwrap(),
            endpoint: cwd.join("owner"),
            instance_nonce: Uuid::new_v4(),
            session_id,
            run_id,
        }),
    }
}

fn tick(driver: &mut Driver, input: WireInput<'_>) -> Result<Vec<ShellEffect>, ShellFailure> {
    let mut out = vec![];
    driver
        .advance(input, &mut |e| out.push(e))
        .map_err(|e| e.0)?;
    Ok(out)
}

fn feed(driver: &mut Driver, value: Value) -> Result<Vec<ShellEffect>, ShellFailure> {
    tick(
        driver,
        WireInput::Record(&serde_json::to_vec(&value).unwrap()),
    )
}

fn writes(events: &[ShellEffect]) -> Vec<Value> {
    events
        .iter()
        .filter_map(|e| match e {
            ShellEffect::Write(bytes) => Some(serde_json::from_slice(bytes).unwrap()),
            _ => None,
        })
        .collect()
}

fn acp_run(kind: ShellKind, timing: AttachmentTiming, resume: bool) -> Driver {
    let cwd = std::env::current_dir().unwrap();
    let mut run = invocation(&cwd, timing != AttachmentTiming::None);
    if resume {
        run.resume = Some(ResumeHandle("session-X".into()));
    }
    let mut driver = Driver::Acp(acp::Acp::new(kind, timing, &run, &cwd).unwrap());
    let init = writes(&tick(&mut driver, WireInput::Started).unwrap());
    assert_eq!(
        init[0],
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{}}})
    );
    driver
}

#[test]
fn custom_text_is_one_shot_and_batch_wrappers_are_rejected() {
    use crate::connect::descriptor::{Continuation, McpDelivery};
    let profile = |executable: &Path| {
        serde_json::from_value::<ShellProfile>(
            json!({"kind":"custom","transport":"text","executable":executable,"desktop":"off"}),
        )
        .unwrap()
    };
    let exe = std::env::current_exe().unwrap();
    let descriptor = profile(&exe).descriptor().unwrap();
    assert_eq!(descriptor.continuation, Continuation::OneShot);
    assert_eq!(descriptor.mcp, McpDelivery::None);
    assert_eq!(descriptor.attachment_timing, AttachmentTiming::None);
    for ext in ["cmd", "CmD", "BAT", "bat"] {
        assert!(profile(&exe.with_extension(ext)).descriptor().is_err());
    }
}

#[test]
fn acp_early_binding_waits_while_late_binding_never_resends() {
    for timing in [
        AttachmentTiming::EarlyBeforePrompt,
        AttachmentTiming::LateAfterPrompt,
    ] {
        let mut driver = acp_run(ShellKind::Dsh, timing, false);
        let open = writes(
            &feed(
                &mut driver,
                json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}),
            )
            .unwrap(),
        );
        assert_eq!(open[0]["method"], "session/new");
        let server = &open[0]["params"]["mcpServers"][0];
        assert_eq!(server["args"], json!(["mcp", "--attach-only"]));
        assert_eq!(server["env"].as_array().unwrap().len(), 4);
        assert!(server.get("type").is_none());
        let ready = writes(
            &feed(
                &mut driver,
                json!({"jsonrpc":"2.0","id":2,"result":{"sessionId":"session-X"}}),
            )
            .unwrap(),
        );
        let bound = writes(&tick(&mut driver, WireInput::McpBound).unwrap());
        assert_eq!(
            ready.is_empty(),
            timing == AttachmentTiming::EarlyBeforePrompt
        );
        assert_eq!(ready.len() + bound.len(), 1);
        let prompt = ready.iter().chain(&bound).next().unwrap();
        assert_eq!(
            prompt["params"],
            json!({"sessionId":"session-X", "prompt":[{"type":"text","text":"one prompt"}]})
        );
        assert!(writes(&tick(&mut driver, WireInput::McpBound).unwrap()).is_empty());
    }
}

#[test]
fn permission_request_latches_and_preserves_exact_id_in_setup_prompt_and_cancel() {
    for id in [
        json!(99),
        json!("99"),
        json!("unrelated"),
        json!("during-cancel"),
    ] {
        let mut driver = acp_run(ShellKind::Dsh, AttachmentTiming::None, false);
        if id != json!(99) {
            feed(
                &mut driver,
                json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}),
            )
            .unwrap();
            feed(
                &mut driver,
                json!({"jsonrpc":"2.0","id":2,"result":{"sessionId":"session-X"}}),
            )
            .unwrap();
        }
        let cancel =
            json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"session-X"}});
        if id == "during-cancel" {
            let sent = tick(&mut driver, WireInput::Cancel).unwrap();
            assert_eq!(writes(&sent), std::slice::from_ref(&cancel));
            assert!(!sent.iter().any(|e| matches!(e, ShellEffect::CloseStdin)));
        }
        let effects = feed(&mut driver, json!({"jsonrpc":"2.0","method":"session/request_permission","id":id,"params":{"sessionId":"session-X"}})).unwrap();
        assert!(matches!(
            effects[0],
            ShellEffect::Fail(ShellFailure::ShellApprovalRequired)
        ));
        let frames = writes(&effects);
        assert_eq!(
            frames[0],
            json!({"jsonrpc":"2.0","id":id,"result":{"outcome":{"outcome":"cancelled"}}})
        );
        if id == "during-cancel" {
            assert_eq!(frames.len(), 1);
        } else {
            assert_eq!(frames[1], cancel);
        }
        let end = feed(
            &mut driver,
            json!({"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}),
        )
        .unwrap();
        assert!(
            !end.iter()
                .any(|effect| matches!(effect, ShellEffect::Complete(_)))
        );
    }
}

#[test]
fn negotiated_resume_has_priority_and_only_safe_load_versions_can_replay() {
    use ShellFailure::*;
    for (kind, version, caps, expected) in [
        (
            ShellKind::Dsh,
            "",
            json!({"sessionCapabilities":{"resume":{}},"loadSession":true}),
            Some("session/resume"),
        ),
        (
            ShellKind::Agy,
            "",
            json!({"loadSession":true}),
            Some("session/load"),
        ),
        (
            ShellKind::Gemini,
            "0.42.0",
            json!({"loadSession":true}),
            None,
        ),
        (
            ShellKind::Gemini,
            "0.67.9",
            json!({"loadSession":true}),
            None,
        ),
        (ShellKind::Gemini, "", json!({"loadSession":true}), None),
        (
            ShellKind::Gemini,
            "0.68.0",
            json!({"loadSession":true}),
            Some("session/load"),
        ),
        (
            ShellKind::Gemini,
            "0.42.0",
            json!({"sessionCapabilities":{"resume":{}},"loadSession":true}),
            Some("session/resume"),
        ),
        (
            ShellKind::Custom,
            "",
            json!({"sessionCapabilities":{"resume":{"enabled":false}}}),
            None,
        ),
        (ShellKind::Custom, "", json!({}), None),
    ] {
        let mut driver = acp_run(kind, AttachmentTiming::None, true);
        let opening = feed(
            &mut driver,
            json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentCapabilities":caps,"agentInfo":{"version":version}}}),
        );
        let Some(method) = expected else {
            assert_eq!(opening.unwrap_err(), ShellResumeUnavailable);
            continue;
        };
        let frames = writes(&opening.unwrap());
        assert_eq!(frames[0]["method"], method);
        assert_eq!(frames[0]["params"]["sessionId"], "session-X");
        let update = |id: &str, text: &str| {
            json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":id,
            "update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}}})
        };
        assert!(
            feed(&mut driver, update("session-X", "history"))
                .unwrap()
                .is_empty()
        );
        assert!(
            feed(
                &mut driver,
                json!({"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}})
            )
            .unwrap()
            .is_empty()
        );
        let unsupported = writes(
            &feed(
                &mut driver,
                json!({"jsonrpc":"2.0","id":"fs","method":"fs/read_text_file"}),
            )
            .unwrap(),
        );
        assert_eq!(unsupported[0]["id"], "fs");
        assert_eq!(unsupported[0]["error"]["code"], -32601);
        let mut effects = feed(&mut driver, json!({"jsonrpc":"2.0","id":2,"result":null})).unwrap();
        if method == "session/load" {
            assert!(effects.is_empty());
            assert!(
                feed(&mut driver, update("session-X", "queued"))
                    .unwrap()
                    .is_empty()
            );
            let Driver::Acp(acp) = &mut driver else {
                unreachable!()
            };
            acp.prompt_when_ready(true, &mut |effect| effects.push(effect));
        }
        let prompt = writes(&effects);
        assert_eq!(prompt[0]["method"], "session/prompt");
        assert!(
            feed(&mut driver, update("other", "wrong"))
                .unwrap()
                .is_empty()
        );
        let fresh = feed(&mut driver, update("session-X", "fresh")).unwrap();
        assert!(matches!(&fresh[..], [ShellEffect::TextDelta(text)] if text == "fresh"));
        assert_eq!(feed(&mut driver,json!({"jsonrpc":"2.0","id":3,"result":{"sessionId":"other","stopReason":"end_turn"}})).unwrap_err(),ShellProtocolError);
    }
}

#[test]
fn acp_authentication_model_and_protocol_failures_are_distinct() {
    use ShellFailure::*;
    for (kind, code, data, expected) in [
        (ShellKind::Agy, -32000, json!({}), ShellLoginRequired),
        (
            ShellKind::Kiro,
            -32000,
            json!({"errorType":"ModelUnavailable"}),
            ShellProtocolError,
        ),
        (
            ShellKind::Kiro,
            -32000,
            json!({"errorType":"RequestError","retryErrorType":"AuthenticationRequired"}),
            ShellLoginRequired,
        ),
        (ShellKind::Grok, -32601, json!({}), ShellProtocolUnsupported),
    ] {
        let mut driver = acp_run(kind, AttachmentTiming::None, false);
        let result = feed(
            &mut driver,
            json!({"jsonrpc":"2.0","id":1,"error":{"code":code,"data":data}}),
        );
        assert_eq!(result.unwrap_err(), expected);
    }
}

#[cfg(unix)]
mod processes {
    use super::*;
    use crate::shell::ShellFailure::*;
    use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, time::Duration};
    use tokio::{
        sync::{mpsc, watch},
        task::JoinHandle,
        time::{Instant, sleep, timeout},
    };
    use tokio_util::sync::CancellationToken;

    fn script(root: &Path, name: &str, body: &str) -> PathBuf {
        let path = root.join(name);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    fn custom(program: &Path, transport: &str, desktop: bool) -> ShellProfile {
        serde_json::from_value(
            json!({"kind":"custom","executable":program, "transport":transport,
            "desktop":if desktop {"required"} else {"off"}}),
        )
        .unwrap()
    }

    struct Turn {
        task: JoinHandle<Result<ShellReply, ShellFailure>>,
        bound: watch::Sender<bool>,
        revoked: watch::Receiver<Option<ShellFailure>>,
        cancel: CancellationToken,
    }

    impl Turn {
        fn start(invocation: ShellRun, profile: ShellProfile, limit: Duration) -> Self {
            let (bound, rx) = watch::channel(false);
            let (failure, revoked) = watch::channel(None);
            let (progress, _) = mpsc::channel(16);
            let cancel = CancellationToken::new();
            let task = tokio::spawn(run(
                invocation,
                profile,
                Instant::now() + limit,
                rx,
                cancel.clone(),
                progress,
                failure,
            ));
            Self {
                task,
                bound,
                revoked,
                cancel,
            }
        }

        async fn result(self) -> Result<ShellReply, ShellFailure> {
            timeout(Duration::from_secs(6), self.task)
                .await
                .unwrap()
                .unwrap()
        }
    }

    async fn wait_file(path: &Path) -> String {
        timeout(Duration::from_secs(3), async {
            loop {
                if let Ok(text) = fs::read_to_string(path)
                    && !text.is_empty()
                {
                    return text;
                }
                sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap()
    }

    const LIMIT: Duration = Duration::from_secs(4);

    #[tokio::test]
    async fn custom_acp_accepts_late_binding_only_before_matching_end_turn_and_exit_zero() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let program = script(
            root,
            "agent",
            r#"
IFS= read -r init
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentCapabilities":{"sessionCapabilities":{"resume":{}}}}}'
IFS= read -r open
printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"session-X"}}'
printf '%s' "$open" > setup
IFS= read -r prompt
printf '%s\n' "$prompt" >> prompts
while [ ! -f proceed ]; do sleep 0.01; done
printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"session-X","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"answer"}}}}'
printf '%s\n' '{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}'
while IFS= read -r ignored; do :; done
if [ -f fail ]; then exit 7; fi
"#,
        );
        let profile = custom(&program, "acp", true);
        let turn = Turn::start(invocation(root, true), profile.clone(), LIMIT);
        let setup: Value = serde_json::from_str(&wait_file(&root.join("setup")).await).unwrap();
        assert_eq!(
            setup["params"]["cwd"],
            root.canonicalize().unwrap().to_str().unwrap()
        );
        let prompt: Value = serde_json::from_str(&wait_file(&root.join("prompts")).await).unwrap();
        assert_eq!(prompt["method"], "session/prompt");
        turn.bound.send_replace(true);
        fs::write(root.join("proceed"), "yes").unwrap();
        let reply = turn.result().await.unwrap();
        assert_eq!(reply.text, "answer");
        assert_eq!(reply.resume.unwrap().0, "session-X");
        let missing = Turn::start(invocation(root, true), profile.clone(), LIMIT);
        assert_eq!(missing.result().await.unwrap_err(), ShellMcpMissing);
        fs::write(root.join("fail"), "yes").unwrap();
        let turn = Turn::start(invocation(root, true), profile, LIMIT);
        turn.bound.send_replace(true);
        assert_eq!(turn.result().await.unwrap_err(), ShellExited);
        assert_eq!(
            fs::read_to_string(root.join("prompts"))
                .unwrap()
                .lines()
                .count(),
            3
        );
    }

    #[tokio::test]
    async fn approval_revoke_precedes_the_cancelled_reply_and_stays_latched_through_end_turn() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let program = script(
            root,
            "agent",
            r#"
IFS= read -r init
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
IFS= read -r open
printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"session-X"}}'
IFS= read -r prompt
printf '%s\n' '{"jsonrpc":"2.0","id":"007","method":"session/request_permission","params":{"sessionId":"session-X"}}' '{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}'
IFS= read -r response
IFS= read -r cancel
printf '%s\n' "$response" "$cancel" > received
exec sleep 5
"#,
        );
        let mut turn = Turn::start(invocation(root, true), custom(&program, "acp", true), LIMIT);
        turn.bound.send_replace(true);
        timeout(Duration::from_secs(2), turn.revoked.changed())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(*turn.revoked.borrow(), Some(ShellApprovalRequired));
        assert_eq!(turn.result().await.unwrap_err(), ShellApprovalRequired);
        let records = fs::read_to_string(root.join("received")).unwrap();
        let frames: Vec<Value> = records
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            frames[0],
            json!({"jsonrpc":"2.0","id":"007","result":{"outcome":{"outcome":"cancelled"}}})
        );
        assert_eq!(frames[1]["method"], "session/cancel");
    }

    #[tokio::test]
    async fn text_is_literal_deadlines_and_nonzero_exit_never_replay() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let program = script(
            root,
            "agent",
            r#"
printf x >> calls
case "$1" in
  echo) printf '%s' "$2" ;;
  stall) exec sleep 10 ;;
  crash) kill -KILL "$$" ;;
  descendant) (sleep 1; printf late) & exit 0 ;;
  fail) printf 'must be discarded'; exit 8 ;;
esac
"#,
        );
        for (action, reason) in [
            ("stall", ShellTimeout),
            ("crash", ShellExited),
            ("descendant", ShellExited),
            ("fail", ShellExited),
        ] {
            let mut profile = custom(&program, "text", false);
            profile.argv = Some(vec![action.into()]);
            let limit = if action == "stall" {
                Duration::from_millis(200)
            } else {
                LIMIT
            };
            let mut request = invocation(root, false);
            request.prompt = "x".repeat(256 * 1024);
            let turn = Turn::start(request, profile, limit);
            assert_eq!(turn.result().await.unwrap_err(), reason);
        }
        let profile: ShellProfile =
            serde_json::from_value(json!({"kind":"custom","transport":"text","desktop":"off",
            "executable":program,"argv":["echo","{prompt}"],"input":"argument"}))
            .unwrap();
        let mut request = invocation(root, false);
        request.prompt = "$(touch unsafe) | literal\nsecond".into();
        let reply = Turn::start(request, profile, LIMIT).result().await.unwrap();
        assert_eq!(reply.text, "$(touch unsafe) | literal\nsecond");
        assert!(!root.join("unsafe").exists());
        assert!(reply.resume.is_none());
        assert_eq!(fs::read_to_string(root.join("calls")).unwrap(), "xxxxx");
    }

    #[tokio::test]
    async fn stdout_and_stderr_stay_bounded_without_blocking_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let program = script(
            root,
            "agent",
            r#"
dd if=/dev/zero bs=1024 count=256 1>&2 2>/dev/null
cat
"#,
        );
        let mut request = invocation(root, false);
        request.prompt = format!("{}界", "x".repeat(32767));
        let reply = Turn::start(request, custom(&program, "text", false), LIMIT)
            .result()
            .await
            .unwrap();
        assert_eq!(reply.text, "x".repeat(32767));
        for body in [
            "dd if=/dev/zero bs=1024 count=257 2>/dev/null",
            "echo malformed",
        ] {
            let program = script(root, "agent", body);
            let turn = Turn::start(
                invocation(root, false),
                custom(&program, "acp", false),
                LIMIT,
            );
            assert_eq!(turn.result().await.unwrap_err(), ShellProtocolError);
        }
    }

    // Install test CLI names only in an isolated test process, never changing
    // the environment of the shared multithreaded harness.
    fn isolated(name: &str) -> Option<PathBuf> {
        if let Some(root) = std::env::var_os("DESKDIVE_AGENT_TEST_ROOT") {
            return Some(root.into());
        }
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .env_clear()
            .current_dir(root)
            .env("DESKDIVE_AGENT_TEST_ROOT", root)
            .env("HOME", root)
            .env(
                "PATH",
                std::env::join_paths([root, Path::new("/usr/bin"), Path::new("/bin")]).unwrap(),
            )
            .env("TMPDIR", root)
            .env("CODEX_HOME", root.join(".codex"))
            .env("CLAUDE_CONFIG_DIR", root.join(".claude"))
            .env("DSH_HOME", root.join(".dsh"))
            .env("GEMINI_CLI_HOME", root.join(".gemini"))
            .env("COPILOT_HOME", root.join(".copilot"))
            .env("GH_HOST", "test.invalid")
            .env("XDG_CONFIG_HOME", root.join(".config"))
            .env("XDG_RUNTIME_DIR", root)
            .env("XDG_DATA_DIRS", "ambient")
            .env("XDG_CONFIG_DIRS", "ambient")
            .env("https_proxy", "http://proxy.invalid")
            .env("HTTPS_PROXY", "http://proxy.invalid")
            .env("CLAUDE_CODE_SESSION_ID", "parent")
            .env("COPILOT_ASSISTED_APPROVAL", "parent")
            .env("GOOSE_MODE", "parent")
            .env("DSH_PERMISSION_MODE", "parent")
            .env("ANTHROPIC_API_KEY", "fake")
            .env("OPENAI_API_KEY", "fake")
            .env("CODEX_THREAD_ID", "parent")
            .env("DESKDIVE_SHELL_RUN_ID", "stale")
            .env("DESKDIVE_SESSION", "x11")
            .env("XDG_SESSION_TYPE", "tty")
            .env("OPENCODE_AUTH_CONTENT", "secret")
            .env("COPILOT_ALLOW_ALL", "parent")
            .args([
                "--exact",
                &format!("shell::tests::processes::{name}"),
                "--test-threads=1",
                "-q",
            ])
            .status()
            .unwrap();
        assert!(status.success());
        None
    }

    fn profile(kind: &str, desktop: bool) -> ShellProfile {
        serde_json::from_value(json!({"kind":kind,"desktop":if desktop {"required"} else {"off"}}))
            .unwrap()
    }

    #[test]
    fn descriptor_environment_and_dsh_callback_do_not_leak_parent_state() {
        let Some(root) =
            isolated("descriptor_environment_and_dsh_callback_do_not_leak_parent_state")
        else {
            return;
        };
        for d in crate::connect::descriptor::SHELL_DESCRIPTORS {
            let required = d.kind != ShellKind::Cline;
            let mut driver = Driver::New(if d.kind == ShellKind::Custom {
                custom(&script(&root, "custom", "exit 0"), "acp", true)
            } else {
                script(&root, d.executable, "exit 0");
                profile(d.id, required)
            });
            let run = invocation(&root, required);
            let spec = driver.prepare(&run).unwrap();
            assert!(spec.program.is_absolute());
            assert_eq!(spec.transport, d.transport);
            let env = |key: &str| {
                spec.env
                    .iter()
                    .find(|(name, _)| name == key)
                    .map(|(_, value)| value.to_str().unwrap())
            };
            for key in [
                "OPENAI_API_KEY",
                "ANTHROPIC_API_KEY",
                "CODEX_THREAD_ID",
                "XDG_CONFIG_DIRS",
                "XDG_DATA_DIRS",
                "CLAUDE_CODE_SESSION_ID",
                "GOOSE_MODE",
                "COPILOT_ASSISTED_APPROVAL",
                "OPENCODE_AUTH_CONTENT",
                "COPILOT_ALLOW_ALL",
                "DSH_PERMISSION_MODE",
                "DESKDIVE_AGENT_TEST_ROOT",
            ] {
                assert_eq!(env(key), None, "{} inherited {key}", d.id);
            }
            for &(key, value) in d.env_set {
                assert_eq!(env(key), Some(value));
            }
            for (key, kind) in [
                ("CODEX_HOME", ShellKind::Codex),
                ("DSH_HOME", ShellKind::Dsh),
                ("CLAUDE_CONFIG_DIR", ShellKind::Claude),
                ("GEMINI_CLI_HOME", ShellKind::Gemini),
                ("COPILOT_HOME", ShellKind::Copilot),
                ("GH_HOST", ShellKind::Copilot),
            ] {
                assert_eq!(env(key).is_some(), d.kind == kind, "{}: {key}", d.id);
            }
            for key in [
                "HOME",
                "PATH",
                "TMPDIR",
                "XDG_CONFIG_HOME",
                "XDG_RUNTIME_DIR",
                "https_proxy",
                "HTTPS_PROXY",
            ] {
                assert_eq!(
                    env(key),
                    std::env::var(key).ok().as_deref(),
                    "{}: {key}",
                    d.id
                );
            }
            assert_eq!(
                env("DESKDIVE_SHELL_RUN_ID").is_some(),
                d.kind == ShellKind::Codex
            );
            if d.kind == ShellKind::Dsh {
                tick(&mut driver, WireInput::Started).unwrap();
                let setup = writes(
                    &feed(
                        &mut driver,
                        json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}),
                    )
                    .unwrap(),
                );
                let server = &setup[0]["params"]["mcpServers"][0];
                assert!(server.get("type").is_none());
                assert_eq!(
                    server["command"],
                    std::env::current_exe()
                        .unwrap()
                        .canonicalize()
                        .unwrap()
                        .to_str()
                        .unwrap()
                );
                assert_eq!(server["env"][2]["value"], run.run_id.to_string());
            }
        }
    }

    #[tokio::test]
    async fn codex_invocation_overrides_are_scoped_and_success_requires_late_binding() {
        let Some(root) =
            isolated("codex_invocation_overrides_are_scoped_and_success_requires_late_binding")
        else {
            return;
        };
        script(
            &root,
            "codex",
            r#"
printf '%s\n' "$@" > argv
cat > prompt
while [ ! -f proceed ]; do sleep 0.01; done
printf '%s\n' '{"type":"thread.started","thread_id":"thread-1"}' '{"type":"turn.started"}' \
'{"type":"item.completed","item":{"type":"reasoning","text":"hidden"}}' \
'{"type":"item.completed","item":{"type":"agent_message","text":"answer"}}' \
'{"type":"turn.completed"}'
"#,
        );
        let config = root.join(".codex/config.toml");
        fs::create_dir_all(config.parent().unwrap()).unwrap();
        let binary = std::env::current_exe().unwrap();
        let managed = format!(
            "[mcp_servers.deskdive]\ncommand='{}'\nargs=['mcp']\n",
            binary.display()
        );
        for incompatible in [
            format!("{managed}enabled=false\n"),
            managed.replace(binary.to_str().unwrap(), "/custom"),
        ] {
            fs::write(&config, &incompatible).unwrap();
            let err = Turn::start(invocation(&root, true), profile("codex", true), LIMIT)
                .result()
                .await
                .unwrap_err();
            assert_eq!(err, ShellAttachFailed);
            assert_eq!(fs::read_to_string(&config).unwrap(), incompatible);
            assert!(!root.join("argv").exists());
        }
        fs::write(&config, &managed).unwrap();
        let mut request = invocation(&root, true);
        request.resume = Some(ResumeHandle("thread-1".into()));
        let spec = Driver::New(profile("codex", true))
            .prepare(&request)
            .unwrap();
        let args: Vec<_> = spec.args.iter().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(&args[..2], ["exec", "-c"]);
        assert_eq!(&args[3..], ["--json", "resume", "thread-1", "-"]);
        let parsed: toml::Value = toml::from_str(args[2]).unwrap();
        let server = &parsed["mcp_servers"]["deskdive"];
        assert_eq!(
            server["command"].as_str(),
            binary.canonicalize().unwrap().to_str()
        );
        assert_eq!(server["required"].as_bool(), Some(true));
        assert_eq!(server["startup_readiness"].as_str(), Some("connection"));
        assert_eq!(
            server["args"].as_array().unwrap(),
            &["mcp".into(), "--attach-only".into()]
        );
        // An X11 Owner's endpoint is scoped by these variables.
        let names = server["env_vars"].as_array().unwrap();
        for name in ["DISPLAY", "XDG_SESSION_TYPE", "DESKDIVE_SESSION"] {
            assert_eq!(names.contains(&name.into()), cfg!(target_os = "linux"));
        }
        assert_eq!(
            names.len(),
            if cfg!(target_os = "linux") { 4 + 9 } else { 4 }
        );
        assert_eq!(
            spec.env
                .iter()
                .filter(|(key, _)| key.to_str().unwrap().starts_with("DESKDIVE_"))
                .count(),
            if cfg!(target_os = "linux") { 5 } else { 4 }
        );
        let bound = Turn::start(request, profile("codex", true), LIMIT);
        assert_eq!(wait_file(&root.join("prompt")).await, "one prompt");
        bound.bound.send_replace(true);
        fs::write(root.join("proceed"), "yes").unwrap();
        let reply = bound.result().await.unwrap();
        assert_eq!(reply.text, "answer");
        assert_eq!(reply.resume.unwrap().0, "thread-1");
        let missing = Turn::start(invocation(&root, true), profile("codex", true), LIMIT);
        assert_eq!(missing.result().await.unwrap_err(), ShellMcpMissing);
        let off = Driver::New(profile("codex", false))
            .prepare(&invocation(&root, false))
            .unwrap();
        assert!(
            off.args
                .iter()
                .any(|a| a == "mcp_servers.deskdive.enabled=false")
        );
        assert!(
            !off.env
                .iter()
                .any(|(k, _)| k.to_str().unwrap().starts_with("DESKDIVE_"))
        );
        assert_eq!(fs::read_to_string(config).unwrap(), managed);
    }

    #[test]
    fn deskdive_session_reaches_only_linux_agents_with_a_desktop_binding() {
        let Some(root) =
            isolated("deskdive_session_reaches_only_linux_agents_with_a_desktop_binding")
        else {
            return;
        };
        assert_eq!(std::env::var("DESKDIVE_SESSION").unwrap(), "x11");
        let linux = cfg!(target_os = "linux");
        for kind in ["codex", "opencode"] {
            script(&root, kind, "");
            for desktop in [true, false] {
                let spec = Driver::New(profile(kind, desktop))
                    .prepare(&invocation(&root, desktop))
                    .unwrap();
                let value = |name: &str| {
                    let mut found = spec.env.iter().filter(|(key, _)| key == name);
                    let value = found.next().map(|(_, value)| value.to_str().unwrap());
                    assert!(found.next().is_none());
                    value
                };
                assert_eq!(
                    value("DESKDIVE_SESSION"),
                    (linux && desktop).then_some("x11"),
                    "{kind} {desktop}"
                );
                assert_eq!(value("XDG_SESSION_TYPE"), linux.then_some("tty"));
                if !desktop {
                    assert!(
                        !spec
                            .env
                            .iter()
                            .any(|(key, _)| key.to_str().unwrap().starts_with("DESKDIVE_"))
                    );
                }
            }
        }
    }

    #[tokio::test]
    async fn claude_private_file_removed_on_all_exits_and_ambient_desktop_off_refused() {
        let Some(root) =
            isolated("claude_private_file_removed_on_all_exits_and_ambient_desktop_off_refused")
        else {
            return;
        };
        script(
            &root,
            "claude",
            r#"
cat > prompt
while [ "$#" -gt 0 ]; do
  if [ "$1" = "--mcp-config" ]; then printf '%s' "$2" > config_path; break; fi
  shift
done
while [ ! -f proceed ]; do sleep 0.01; done
if [ -f fail ]; then exit 8; fi
printf '%s\n' '{"type":"system","subtype":"init","session_id":"session-Y"}' \
'{"type":"assistant","message":{"content":[{"type":"thinking","thinking":"hidden"}]}}' \
'{"type":"result","subtype":"success","session_id":"session-Y","result":"only final"}'
"#,
        );
        for outcome in ["success", "cancel", "failure"] {
            let request = invocation(&root, true);
            let run_id = request.run_id.to_string();
            let turn = Turn::start(request, profile("claude", true), LIMIT);
            let path = PathBuf::from(wait_file(&root.join("config_path")).await);
            assert!(path.is_absolute());
            let file = crate::private_fs::open_private(&path).unwrap();
            assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
            let json: Value = serde_json::from_reader(file).unwrap();
            let entry = &json["mcpServers"]["deskdive"];
            assert_eq!(entry["args"], json!(["mcp", "--attach-only"]));
            assert_eq!(entry["env"].as_object().unwrap().len(), 4);
            assert_eq!(entry["env"]["DESKDIVE_SHELL_RUN_ID"], run_id);
            let prompt: Value =
                serde_json::from_str(&fs::read_to_string(root.join("prompt")).unwrap()).unwrap();
            assert_eq!(prompt["message"]["content"], "one prompt");
            turn.bound.send_replace(true);
            if outcome == "cancel" {
                turn.cancel.cancel();
            } else {
                if outcome == "failure" {
                    fs::write(root.join("fail"), "1").unwrap();
                }
                fs::write(root.join("proceed"), "1").unwrap();
            }
            let result = turn.result().await;
            match outcome {
                "success" => {
                    let reply = result.unwrap();
                    assert_eq!(reply.text, "only final");
                    assert_eq!(reply.resume.unwrap().0, "session-Y");
                }
                "failure" => assert_eq!(result.unwrap_err(), ShellExited),
                _ => assert_eq!(result.unwrap_err(), ShellInterrupted),
            }
            assert!(!path.exists());
            fs::remove_file(root.join("config_path")).unwrap();
            fs::remove_file(root.join("prompt")).unwrap();
            let _ = fs::remove_file(root.join("proceed"));
        }
        let ambient = root.join(".claude.json");
        let managed=json!({"mcpServers":{"deskdive":{"command":std::env::current_exe().unwrap(),"args":["mcp"]}}}).to_string();
        fs::write(&ambient, &managed).unwrap();
        let result = Turn::start(invocation(&root, false), profile("claude", false), LIMIT)
            .result()
            .await;
        assert_eq!(result.unwrap_err(), ShellAttachFailed);
        assert!(!root.join("prompt").exists());
        assert_eq!(fs::read_to_string(&ambient).unwrap(), managed);
        fs::write(
            &ambient,
            r#"{"mcpServers":{"other":{"command":"unrelated"}}}"#,
        )
        .unwrap();
        let off = Driver::New(profile("claude", false))
            .prepare(&invocation(&root, false))
            .unwrap();
        assert!(
            !off.args
                .iter()
                .any(|arg| arg == "--mcp-config" || arg == "--strict-mcp-config")
        );
        assert!(
            !off.env
                .iter()
                .any(|(key, _)| key.to_str().unwrap().starts_with("DESKDIVE_"))
        );
    }
}
