use super::{ConnectOutcome::*, HostKind, connect, disconnect};
use serde_json::{Value, json};
use std::{env, fs, io};

#[test]
fn json_edits_replace_atomically_and_preserve_bom_mode_and_other_settings() {
    #[cfg(unix)]
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let exe = env::current_exe().unwrap();
    for host in [HostKind::Antigravity, HostKind::OpenCode] {
        let (mut original, servers, entry) = if host == HostKind::OpenCode {
            (
                json!({"mcp":{"servers":{"custom":{"type":"local","command":["wrapper","mcp"]}}}}),
                "/mcp/servers",
                json!({"type":"local","command":[exe,"mcp"]}),
            )
        } else {
            (
                json!({"mcpServers":{"custom":{"command":"wrapper","args":["mcp"]}}}),
                "/mcpServers",
                json!({"command":exe,"args":["mcp"]}),
            )
        };
        original["env"] = json!({"OPENAI_BASE_URL":"https://private.invalid/v1"});
        let mut registered = original.clone();
        registered.pointer_mut(servers).unwrap()["deskdive"] = entry;

        for prefix in ["\u{feff}", ""] {
            fs::write(&path, format!("{prefix}{original}")).unwrap();
            #[cfg(unix)]
            fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
            for (expected, config) in [
                (Added, &registered),
                (AlreadyConnected, &registered),
                (Removed, &original),
                (AlreadyDisconnected, &original),
            ] {
                #[cfg(unix)]
                let before = fs::metadata(&path).unwrap();
                let outcome = match expected {
                    Added | AlreadyConnected => connect(host, &exe, Some(&path)),
                    Removed | AlreadyDisconnected => disconnect(host, Some(&path)),
                    Updated => unreachable!(),
                };
                assert_eq!(outcome.unwrap(), expected);
                let raw = fs::read_to_string(&path).unwrap();
                let parsed: Value =
                    serde_json::from_str(raw.strip_prefix(prefix).unwrap()).unwrap();
                assert_eq!(&parsed, config);
                #[cfg(unix)]
                {
                    let after = fs::metadata(&path).unwrap();
                    assert_eq!(after.mode() & 0o777, 0o640);
                    assert_eq!(
                        before.ino() != after.ino(),
                        matches!(expected, Added | Removed)
                    );
                }
            }
        }
    }
}

#[test]
fn malformed_json_after_bom_reports_the_syntax_error_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let raw = "\u{feff}{\n  \"env\": }";
    fs::write(&path, raw).unwrap();
    for host in [HostKind::ClaudeCode, HostKind::OpenCode] {
        for result in [
            connect(host, &env::current_exe().unwrap(), Some(&path)),
            disconnect(host, Some(&path)),
        ] {
            let err = result.unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidData);
            assert!(err.to_string().contains("line 2"), "{err}");
            assert_eq!(fs::read_to_string(&path).unwrap(), raw);
        }
    }
}

#[test]
fn same_named_wrapper_is_never_overwritten_or_removed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config");
    let exe = env::current_exe().unwrap();
    let wrapper = dir.path().join(exe.file_name().unwrap());
    let standard = json!({"mcpServers":{"deskdive":{"command":wrapper,"args":["mcp"]}}});
    let opencode =
        json!({"mcp":{"servers":{"deskdive":{"type":"local","command":[wrapper,"mcp"]}}}});
    let codex = format!(
        "[mcp_servers.deskdive]\ncommand = {}\nargs = ['mcp']\n",
        json!(wrapper)
    );
    for (host, raw) in [
        (HostKind::Cursor, format!("\u{feff}{standard}")),
        (HostKind::OpenCode, format!("\u{feff}{opencode}")),
        (HostKind::Codex, codex),
    ] {
        fs::write(&path, &raw).unwrap();
        assert_eq!(connect(host, &exe, Some(&path)).unwrap(), AlreadyConnected);
        assert_eq!(disconnect(host, Some(&path)).unwrap(), AlreadyDisconnected);
        assert_eq!(fs::read_to_string(&path).unwrap(), raw);
    }
}

#[test]
fn codex_round_trip_preserves_custom_server_and_base_url() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let raw = "[env]\nOPENAI_BASE_URL = 'https://private.invalid'\n\n[mcp_servers.custom]\ncommand = 'wrapper'\nargs = ['mcp']\n";
    fs::write(&path, raw).unwrap();
    let exe = env::current_exe().unwrap();
    assert_eq!(connect(HostKind::Codex, &exe, Some(&path)).unwrap(), Added);
    let saved = fs::read_to_string(&path).unwrap();
    let config: toml::Value = toml::from_str(&saved).unwrap();
    assert_eq!(
        config["mcp_servers"]["deskdive"]["command"].as_str(),
        exe.to_str()
    );
    // Codex drops these on Linux unless the entry names them. No values.
    let env_vars = config["mcp_servers"]["deskdive"].get("env_vars");
    if cfg!(target_os = "linux") {
        assert_eq!(
            json!(env_vars),
            json!([
                "WAYLAND_DISPLAY",
                "DISPLAY",
                "XAUTHORITY",
                "XDG_RUNTIME_DIR",
                "XDG_SESSION_TYPE",
                "XDG_CURRENT_DESKTOP",
                "HYPRLAND_INSTANCE_SIGNATURE",
                "DBUS_SESSION_BUS_ADDRESS",
                "DESKDIVE_SESSION"
            ])
        );
    } else {
        assert_eq!(env_vars, None);
    }
    assert!(saved.starts_with(raw));
    assert_eq!(
        connect(HostKind::Codex, &exe, Some(&path)).unwrap(),
        AlreadyConnected
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    assert_eq!(disconnect(HostKind::Codex, Some(&path)).unwrap(), Removed);
    assert_eq!(fs::read_to_string(&path).unwrap(), raw);
}

#[test]
fn codex_entry_without_env_vars_is_updated_only_on_linux() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let exe = env::current_exe().unwrap();
    let change = |add: bool| {
        if add {
            connect(HostKind::Codex, &exe, Some(&path)).unwrap()
        } else {
            disconnect(HostKind::Codex, Some(&path)).unwrap()
        }
    };
    connect(HostKind::Codex, &exe, Some(&path)).unwrap();
    let fresh: toml::Value = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();

    let rest = "[mcp_servers.other]\ncommand = 'keep' # mine\n";
    let command = json!(exe);
    for old in [
        format!("[mcp_servers.deskdive]\ncommand = {command}\nargs = ['mcp']\n"),
        format!("[mcp_servers]\ndeskdive = {{ command = {command}, args = ['mcp'] }}\n"),
    ] {
        let raw = format!("{old}\n{rest}");
        fs::write(&path, &raw).unwrap();
        if cfg!(target_os = "linux") {
            assert_eq!(change(true), Updated);
            let saved = fs::read_to_string(&path).unwrap();
            let config: toml::Value = toml::from_str(&saved).unwrap();
            assert_eq!(
                config["mcp_servers"]["deskdive"],
                fresh["mcp_servers"]["deskdive"]
            );
            assert!(saved.ends_with(rest), "{saved}");
        }
        let saved = fs::read_to_string(&path).unwrap();
        assert_eq!(change(true), AlreadyConnected);
        assert_eq!(fs::read_to_string(&path).unwrap(), saved);

        // Both the old and the updated entry can be removed.
        for managed in [&raw, &saved] {
            fs::write(&path, managed).unwrap();
            assert_eq!(change(false), Removed);
            let left = fs::read_to_string(&path).unwrap();
            assert!(!left.contains("deskdive") && left.ends_with(rest), "{left}");
        }
    }
}

#[test]
fn customized_codex_env_vars_are_never_changed_or_removed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let exe = env::current_exe().unwrap();
    connect(HostKind::Codex, &exe, Some(&path)).unwrap();
    let fresh = fs::read_to_string(&path).unwrap();
    let old = format!(
        "[mcp_servers.deskdive]\ncommand = {}\nargs = ['mcp']\n",
        json!(exe)
    );
    let mut custom = vec![
        format!("{old}env_vars = []\n"),
        format!("{old}env_vars = ['DISPLAY']\n"),
        format!("{old}env_vars = 'DISPLAY'\n"),
        format!("{old}enabled = false\n"),
        format!("{old}env = {{ DISPLAY = ':1' }}\n"),
        format!("{fresh}enabled = false\n"),
    ];
    if cfg!(target_os = "linux") {
        custom.push(fresh.replace("\"DISPLAY\"", "\"DISPLAY\", \"EXTRA\""));
        custom.push(fresh.replace("\"DISPLAY\"", "{ name = \"DISPLAY\" }"));
    }
    for raw in custom {
        fs::write(&path, &raw).unwrap();
        assert_eq!(
            connect(HostKind::Codex, &exe, Some(&path)).unwrap(),
            AlreadyConnected,
            "{raw}"
        );
        assert_eq!(
            disconnect(HostKind::Codex, Some(&path)).unwrap(),
            AlreadyDisconnected,
            "{raw}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), raw);
    }
}

#[test]
fn copilot_path_precedence_and_defaults() {
    use super::copilot_config_path;
    use std::ffi::OsStr;
    use std::path::{Path, PathBuf};

    let home = std::env::temp_dir().join("h");
    let cfg = std::env::temp_dir().join("x").join("c.json");
    let ch = std::env::temp_dir().join("ch");
    let default: PathBuf = home.join(".copilot/mcp-config.json");
    let p = |c: Option<&Path>, e: Option<&OsStr>| copilot_config_path(c, e, Some(&home));
    assert_eq!(p(None, None).unwrap(), default);
    assert_eq!(
        p(None, Some(ch.as_os_str())).unwrap(),
        ch.join("mcp-config.json")
    );
    assert_eq!(p(Some(&cfg), Some(ch.as_os_str())).unwrap(), cfg);
    assert_eq!(p(Some(&cfg), Some(OsStr::new("rel"))).unwrap(), cfg);
    for blank in ["", "  \t"] {
        assert_eq!(p(None, Some(OsStr::new(blank))).unwrap(), default);
    }
}

#[test]
fn copilot_host_clap_names() {
    use clap::ValueEnum;
    let v = HostKind::GithubCopilot.to_possible_value().unwrap();
    assert_eq!(v.get_name(), "github-copilot");
    assert!(v.matches("copilot", false));
}

#[cfg(unix)]
#[test]
fn copilot_non_utf8_home_is_not_unset() {
    use super::copilot_config_path;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    let home = std::env::temp_dir().join("h");
    let abs_bad = OsStr::from_bytes(b"/tmp/\xff");
    assert_eq!(
        copilot_config_path(None, Some(abs_bad), Some(&home)).unwrap(),
        Path::new(abs_bad).join("mcp-config.json")
    );
    let rel_bad = OsStr::from_bytes(b"rel\xff");
    assert!(copilot_config_path(None, Some(rel_bad), Some(&home)).is_err());
}

#[test]
fn copilot_path_rejects_relative_home_and_missing_home() {
    use super::copilot_config_path;
    use std::ffi::OsStr;

    let home = std::env::temp_dir().join("h");
    let err = copilot_config_path(None, Some(OsStr::new("rel/dir")), Some(&home)).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert!(copilot_config_path(None, None, None).is_err());
}

#[test]
fn copilot_entry_has_exact_four_fields_and_is_managed() {
    use super::{copilot_entry, is_managed_copilot};

    let exe = env::current_exe().unwrap().to_str().unwrap().to_owned();
    let e = copilot_entry(&exe);
    assert_eq!(
        e,
        json!({"type":"local","command":exe,"args":["mcp"],"tools":["*"]})
    );
    assert!(is_managed_copilot(&e));
}

#[test]
fn copilot_managed_check_is_exact() {
    use super::{copilot_entry, is_managed_copilot};

    let exe = env::current_exe().unwrap().to_str().unwrap().to_owned();
    let abs = |name: &str| std::env::temp_dir().join(name);
    let base = copilot_entry(&exe);
    let mut v = base.clone();
    v["tools"] = json!(["read"]);
    assert!(!is_managed_copilot(&v));
    let mut v = base.clone();
    v["env"] = json!({"A":"b"});
    assert!(!is_managed_copilot(&v));
    let mut v = base.clone();
    v["args"] = json!(["mcp", "--x"]);
    assert!(!is_managed_copilot(&v));
    let mut v = base.clone();
    v["type"] = json!("http");
    assert!(!is_managed_copilot(&v));
    let mut v = base.clone();
    v["command"] = json!("deskdive");
    assert!(!is_managed_copilot(&v));
    let mut v = base.clone();
    v["command"] = json!(abs("other-exe").to_str().unwrap());
    assert!(!is_managed_copilot(&v));
    let mut v = base.clone();
    let other_dir = abs("elsewhere").join(env::current_exe().unwrap().file_name().unwrap());
    v["command"] = json!(other_dir.to_str().unwrap());
    assert!(!is_managed_copilot(&v));
    let mut v = base.clone();
    v["tools"] = json!(["*", "x"]);
    assert!(!is_managed_copilot(&v));
    let mut v = base;
    v.as_object_mut().unwrap().remove("type");
    assert!(!is_managed_copilot(&v));
    assert!(!is_managed_copilot(&json!({"command":exe,"args":["mcp"]})));
}

#[test]
fn built_in_shell_launch_contracts_are_independent_of_host_registration() {
    use super::descriptor::{
        AttachmentTiming::*, Continuation::*, McpDelivery, ShellKind, ShellTier::*, ShellTransport,
        shell_descriptor,
    };

    // These strings are expected argv tokens, never a shell command.
    let rows: &[(&str, &str, &str, &str)] = &[
        (
            "claude",
            "claude -p --input-format stream-json --output-format stream-json --verbose",
            "",
            "CLAUDECODE CLAUDE_CODE_ENTRYPOINT CLAUDE_CODE_SESSION_ID",
        ),
        (
            "codex",
            "codex exec --json -",
            "",
            "CODEX_THREAD_ID CODEX_SESSION_ID",
        ),
        (
            "agy",
            "agy acp",
            "AGY_CLI_DISABLE_AUTO_UPDATE=true",
            "AGY_PERMISSION_MODE AGY_AUTO_APPROVE",
        ),
        (
            "opencode",
            "opencode acp",
            "OPENCODE_CLIENT=acp OPENCODE_ENABLE_QUESTION_TOOL=false",
            "OPENCODE_AUTH_CONTENT OPENCODE_PERMISSION OPENCODE_CONFIG_CONTENT OPENCODE_CONFIG OPENCODE_CONFIG_DIR",
        ),
        (
            "gemini",
            "gemini --acp --approval-mode default",
            "NO_BROWSER=true",
            "GEMINI_APPROVAL_MODE GEMINI_YOLO",
        ),
        ("dsh", "dsh --profile acp", "", "DSH_PERMISSION_MODE"),
        ("custom", "", "", ""),
        (
            "cursor",
            "cursor-agent --disable-auto-update acp",
            "",
            "CURSOR_AUTO_APPROVE CURSOR_UNSAFE_ALLOW_ALL",
        ),
        (
            "copilot",
            "copilot --acp",
            "",
            "COPILOT_ALLOW_ALL COPILOT_ASSISTED_APPROVAL",
        ),
        ("qwen", "qwen --acp", "", "QWEN_APPROVAL_MODE QWEN_YOLO"),
        ("goose", "goose acp", "", "GOOSE_MODE"),
        (
            "droid",
            "droid exec --output-format acp",
            "DROID_DISABLE_AUTO_UPDATE=true FACTORY_DROID_AUTO_UPDATE_ENABLED=false",
            "",
        ),
        ("grok", "grok agent stdio", "", ""),
        (
            "cline",
            "cline --acp",
            "CLINE_SESSION_BACKEND_MODE=local",
            "",
        ),
        (
            "kiro",
            "kiro-cli acp --agent-engine v3 --auth-method cli",
            "",
            "",
        ),
    ];
    for &(id, line, set, scrub) in rows {
        let kind: ShellKind = serde_json::from_value(json!(id)).unwrap();
        let d = shell_descriptor(kind).unwrap();
        let mut tokens = line.split_ascii_whitespace();
        assert_eq!(d.executable, tokens.next().unwrap_or_default(), "{id}");
        assert!(d.args.iter().copied().eq(tokens), "{id}");
        assert!(
            d.env_set.iter().copied().eq(set
                .split_ascii_whitespace()
                .map(|s| s.split_once('=').unwrap())),
            "{id}"
        );
        for key in scrub.split_ascii_whitespace() {
            assert!(d.env_scrub.contains(&key), "{id} must scrub {key}");
        }
        let tier = match id {
            "claude" | "codex" | "agy" | "opencode" | "gemini" | "dsh" | "custom" => A,
            _ => B,
        };
        assert_eq!(d.tier, tier, "{id}");
        let expected = match id {
            "claude" => (
                ShellTransport::Ndjson,
                McpDelivery::ClaudeConfig,
                LateAfterPrompt,
                ClaudeSession,
            ),
            "codex" => (
                ShellTransport::Ndjson,
                McpDelivery::CodexOverride,
                LateAfterPrompt,
                CodexThread,
            ),
            "cline" => (
                ShellTransport::AcpStdio,
                McpDelivery::None,
                None,
                AcpNegotiated,
            ),
            "custom" => (
                ShellTransport::AcpStdio,
                McpDelivery::AcpServers,
                LateAfterPrompt,
                AcpNegotiated,
            ),
            _ => (
                ShellTransport::AcpStdio,
                McpDelivery::AcpServers,
                EarlyBeforePrompt,
                AcpNegotiated,
            ),
        };
        assert_eq!(
            (d.transport, d.mcp, d.attachment_timing, d.continuation),
            expected,
            "{id}"
        );
        if tier == B {
            for desktop in ["off", "required"] {
                let profile: crate::config::ShellProfile =
                    serde_json::from_value(json!({"kind":id,"desktop":desktop})).unwrap();
                assert_eq!(
                    profile.descriptor().is_ok(),
                    desktop == "off" || id != "cline",
                    "{id}"
                );
            }
        }
    }
}

#[test]
fn codex_persistent_entries_never_own_invocation_options() {
    use super::descriptor::codex_registration;
    let exe = env::current_exe().unwrap();
    let raw = format!(
        "[mcp_servers.deskdive]\ncommand={}\nargs=['mcp']\n",
        json!(exe)
    );
    assert!(codex_registration(&raw).unwrap());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    connect(HostKind::Codex, &exe, Some(&path)).unwrap();
    assert!(codex_registration(&fs::read_to_string(&path).unwrap()).unwrap());
    assert!(!codex_registration("[mcp_servers.other]").unwrap());
    for custom in [
        format!("{raw}env_vars=['DESKDIVE_SHELL_RUN_ID']\n"),
        format!("{raw}enabled=false\n"),
        raw.replace("['mcp']", "['mcp', '--attach-only']"),
    ] {
        assert_eq!(
            codex_registration(&custom).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
    }
}
