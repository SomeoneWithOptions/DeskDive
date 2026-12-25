//! Per-invocation executable, environment and MCP delivery. Persistent host
//! registration remains entirely in connect.
use super::{McpBinding, ShellError, ShellFailure::*, ShellRun, SpawnSpec};
use crate::{
    config::ShellProfile,
    connect::{
        CODEX_ENV_VARS, HostKind,
        descriptor::{
            SHELL_DESCRIPTORS, ShellDescriptor, ShellKind, codex_registration, host_descriptor,
        },
    },
    private_fs,
};
use serde_json::{Value, json};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const BINDING_KEYS: [&str; 4] = [
    "DESKDIVE_IPC_ENDPOINT",
    "DESKDIVE_IPC_INSTANCE",
    "DESKDIVE_SHELL_RUN_ID",
    "DESKDIVE_SHELL_SESSION_ID",
];

impl McpBinding {
    fn environment(&self) -> Result<[(&'static str, String); 4], ShellError> {
        let endpoint = self.endpoint.to_str().ok_or(ShellAttachFailed)?;
        Ok([
            (BINDING_KEYS[0], endpoint.into()),
            (BINDING_KEYS[1], self.instance_nonce.to_string()),
            (BINDING_KEYS[2], self.run_id.to_string()),
            (BINDING_KEYS[3], self.session_id.clone()),
        ])
    }

    fn command(&self) -> Result<String, ShellError> {
        self.executable
            .canonicalize()
            .ok()
            .and_then(|path| path.into_os_string().into_string().ok())
            .ok_or(ShellAttachFailed.into())
    }

    pub(super) fn acp_server(&self) -> Result<Value, ShellError> {
        // DSH selects the stdio transport by the absence of a type field.
        let env: Vec<_> = self
            .environment()?
            .into_iter()
            .map(|(name, value)| json!({"name":name, "value":value}))
            .collect();
        Ok(
            json!({"name":"deskdive", "command":self.command()?, "args":["mcp","--attach-only"], "env":env}),
        )
    }

    fn codex_override(&self) -> Result<OsString, ShellError> {
        use toml_edit::{Array, InlineTable};
        let mut table = InlineTable::new();
        table.insert("command", self.command()?.into());
        table.insert(
            "args",
            ["mcp", "--attach-only"]
                .into_iter()
                .collect::<Array>()
                .into(),
        );
        // The callback derives its endpoint from the display variables. Without
        // them it refuses the endpoint of a display-scoped Owner.
        table.insert(
            "env_vars",
            BINDING_KEYS
                .iter()
                .chain(CODEX_ENV_VARS)
                .copied()
                .collect::<Array>()
                .into(),
        );
        table.insert("required", true.into());
        table.insert("startup_readiness", "connection".into());
        Ok(format!("mcp_servers.deskdive={table}").into())
    }

    fn claude_config(&self) -> Result<PrivateConfig, ShellError> {
        let env: serde_json::Map<_, _> = self
            .environment()?
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.into()))
            .collect();
        let body = json!({"mcpServers":{"deskdive":{"command":self.command()?, "args":["mcp","--attach-only"], "env":env}}});
        let path = env::temp_dir().join(format!("deskdive-{}.json", Uuid::new_v4()));
        let mut file = private_fs::create_private(&path).map_err(|_| ShellAttachFailed)?;
        let guard = PrivateConfig(path);
        file.write_all(body.to_string().as_bytes())
            .map_err(|_| ShellAttachFailed)?;
        Ok(guard)
    }
}

pub(super) struct PrivateConfig(PathBuf);

impl Drop for PrivateConfig {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn environment(descriptor: &ShellDescriptor) -> Vec<(OsString, OsString)> {
    #[cfg(unix)]
    const SYSTEM: &[&str] = &[
        "HOME",
        "USER",
        "LOGNAME",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "TMPDIR",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
        "XDG_RUNTIME_DIR",
        "DBUS_SESSION_BUS_ADDRESS",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
        #[cfg(target_os = "linux")]
        "XDG_SESSION_TYPE",
    ];
    #[cfg(windows)]
    const SYSTEM: &[&str] = &[
        "SystemRoot",
        "WINDIR",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "ProgramData",
        "TEMP",
        "TMP",
        "PATHEXT",
    ];
    const COMMON: &[&str] = &[
        "PATH",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
        "no_proxy",
    ];
    let extra: &[&str] = match descriptor.kind {
        ShellKind::Codex => &["CODEX_HOME"],
        ShellKind::Claude => &["CLAUDE_CONFIG_DIR"],
        ShellKind::Gemini => &["GEMINI_CLI_HOME"],
        ShellKind::Dsh => &["DSH_HOME"],
        ShellKind::Copilot => &["COPILOT_HOME", "GH_HOST"],
        _ => &[],
    };
    let mut env: Vec<_> = SYSTEM
        .iter()
        .chain(COMMON)
        .chain(extra)
        .filter(|key| !descriptor.env_scrub.contains(key))
        .filter_map(|key| env::var_os(key).map(|value| (OsString::from(key), value)))
        .collect();
    env.extend(
        descriptor
            .env_set
            .iter()
            .map(|&(key, value)| (key.into(), value.into())),
    );
    env
}

fn executable(path: &Path) -> Option<PathBuf> {
    if !path.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if path.metadata().ok()?.permissions().mode() & 0o111 == 0 {
            return None;
        }
    }
    path.canonicalize().ok()
}

fn resolve(name: &str, args: &mut Vec<OsString>) -> Result<PathBuf, ShellError> {
    let path = env::var_os("PATH").ok_or(ShellNotFound)?;
    for dir in env::split_paths(&path).filter(|p| p.is_absolute()) {
        #[cfg(unix)]
        {
            let _ = &args;
            if let Some(program) = executable(&dir.join(name)) {
                return Ok(program);
            }
        }
        #[cfg(windows)]
        {
            if let Some(program) = executable(&dir.join(format!("{name}.exe"))) {
                return Ok(program);
            }
            if let Some(entry) = node_entry(&dir, name) {
                let node = env::split_paths(&path)
                    .filter(|p| p.is_absolute())
                    .find_map(|p| executable(&p.join("node.exe")))
                    .ok_or(ShellNotFound)?;
                args.insert(0, entry.into());
                return Ok(node);
            }
        }
    }
    Err(ShellNotFound.into())
}

#[cfg(windows)]
fn node_entry(dir: &Path, name: &str) -> Option<PathBuf> {
    // Use only a package's own declared JavaScript entry. Never execute a shim.
    let package = match name {
        "codex" => "@openai/codex",
        "claude" => "@anthropic-ai/claude-code",
        "gemini" => "@google/gemini-cli",
        "dsh" => "@deepseek-ai/dsh",
        "copilot" => "@github/copilot",
        "qwen" => "@qwen-code/qwen-code",
        _ => return None,
    };
    let root = dir.join("node_modules").join(package).canonicalize().ok()?;
    let manifest: Value =
        serde_json::from_str(&read_config(&root.join("package.json")).ok()??).ok()?;
    if manifest["name"] != package {
        return None;
    }
    let bin = &manifest["bin"];
    let relative = bin[name].as_str().or_else(|| bin.as_str())?;
    let entry = root.join(relative).canonicalize().ok()?;
    (entry.starts_with(root)
        && entry.is_file()
        && matches!(entry.extension()?.to_str()?, "js" | "mjs" | "cjs"))
    .then_some(entry)
}

// Refuse a configuration we cannot inspect instead of starting an unbound
// managed desktop server. Never rewrite host files to implement isolation.
fn read_config(path: &Path) -> Result<Option<String>, ShellError> {
    const LIMIT: u64 = 8 * 1024 * 1024;
    match path.metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Ok(metadata) if metadata.is_file() && metadata.len() <= LIMIT => {}
        _ => return Err(ShellAttachFailed.into()),
    }
    let mut text = String::new();
    fs::File::open(path)
        .and_then(|file| file.take(LIMIT + 1).read_to_string(&mut text))
        .map_err(|_| ShellAttachFailed)?;
    if text.len() as u64 > LIMIT {
        return Err(ShellAttachFailed.into());
    }
    Ok(Some(text))
}

fn config_home(key: &str, fallback: PathBuf, use_env_home: bool) -> Result<PathBuf, ShellError> {
    let dir = use_env_home
        .then(|| env::var_os(key))
        .flatten()
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or(fallback);
    if !dir.is_absolute() {
        return Err(ShellAttachFailed.into());
    }
    Ok(dir)
}

fn codex_ambient(home: &Path, cwd: &Path, use_env_home: bool) -> Result<bool, ShellError> {
    let primary = config_home("CODEX_HOME", home.join(".codex"), use_env_home)?.join("config.toml");
    let mut managed = false;
    for path in
        std::iter::once(primary).chain(cwd.ancestors().map(|root| root.join(".codex/config.toml")))
    {
        if let Some(raw) = read_config(&path)? {
            managed |= codex_registration(&raw).map_err(|_| ShellAttachFailed)?;
        }
    }
    Ok(managed)
}

fn has_registration(value: &Value) -> bool {
    [
        "/mcpServers/deskdive",
        "/mcp/servers/deskdive",
        "/mcp/deskdive",
    ]
    .iter()
    .any(|key| value.pointer(key).is_some())
}

fn isolate(kind: ShellKind, home: &Path, cwd: &Path, use_env_home: bool) -> Result<(), ShellError> {
    let mut paths = Vec::new();
    let host = match kind {
        ShellKind::Claude => {
            let dir = config_home("CLAUDE_CONFIG_DIR", home.join(".claude"), use_env_home)?;
            paths.extend([dir.join(".claude.json"), dir.join("claude.json")]);
            Some(HostKind::ClaudeCode)
        }
        ShellKind::OpenCode => {
            // XDG_CONFIG_HOME is a system variable forwarded to every Unix profile.
            paths.push(
                config_home("XDG_CONFIG_HOME", home.join(".config"), cfg!(unix))?
                    .join("opencode/opencode.json"),
            );
            Some(HostKind::OpenCode)
        }
        ShellKind::Gemini => {
            paths.push(
                config_home("GEMINI_CLI_HOME", home.to_owned(), use_env_home)?
                    .join(".gemini/settings.json"),
            );
            None
        }
        ShellKind::Cursor => Some(HostKind::Cursor),
        ShellKind::Agy => Some(HostKind::Antigravity),
        ShellKind::Copilot => {
            paths.push(
                config_home("COPILOT_HOME", home.join(".copilot"), use_env_home)?
                    .join("mcp-config.json"),
            );
            Some(HostKind::GithubCopilot)
        }
        _ => None,
    };
    if let Some(host) = host {
        paths.push(home.join(host_descriptor(host).relative_path));
    }
    let project = match kind {
        ShellKind::Claude | ShellKind::Custom => ".mcp.json",
        ShellKind::Gemini => ".gemini/settings.json",
        ShellKind::Cursor => ".cursor/mcp.json",
        ShellKind::OpenCode => "opencode.json",
        _ => "",
    };
    if !project.is_empty() {
        paths.extend(cwd.ancestors().map(|root| root.join(project)));
    }
    for path in paths {
        if let Some(raw) = read_config(&path)? {
            let document: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
                .map_err(|_| ShellAttachFailed)?;
            if has_registration(&document)
                || cwd.ancestors().any(|root| {
                    root.to_str()
                        .and_then(|key| document["projects"].get(key))
                        .is_some_and(has_registration)
                })
            {
                return Err(ShellAttachFailed.into());
            }
        }
    }
    Ok(())
}

pub(super) fn prepare(
    profile: &ShellProfile,
    d: &ShellDescriptor,
    run: &ShellRun,
    private: &mut Option<PrivateConfig>,
) -> Result<SpawnSpec, ShellError> {
    let cwd = run.cwd.canonicalize().map_err(|_| ShellNotFound)?;
    if profile.desktop_required() != run.mcp.is_some()
        || run.mcp.as_ref().is_some_and(|binding| {
            binding.run_id != run.run_id
                || binding.session_id != run.origin.session_id
                || !binding.executable.is_absolute()
                || !binding.endpoint.is_absolute()
        })
    {
        return Err(ShellAttachFailed.into());
    }
    if let Some(handle) = &run.resume {
        check_handle(&handle.0)?;
    }
    let mut env = environment(d);
    // The callback needs the Owner's session to derive the same endpoint.
    // Without a binding no DESKDIVE_* variable may reach the agent.
    if cfg!(target_os = "linux")
        && run.mcp.is_some()
        && let Some(session) = env::var_os("DESKDIVE_SESSION")
    {
        env.push(("DESKDIVE_SESSION".into(), session));
    }
    let mut args = Vec::new();
    let home = env::home_dir().ok_or(ShellAttachFailed)?;
    let program = if d.kind != ShellKind::Custom {
        if d.kind == ShellKind::Codex {
            let managed = codex_ambient(&home, &cwd, true)?;
            args.push("exec".into());
            if let Some(binding) = &run.mcp {
                args.extend(["-c".into(), binding.codex_override()?]);
                env.extend(
                    binding
                        .environment()?
                        .into_iter()
                        .map(|(k, v)| (k.into(), v.into())),
                );
            } else if managed {
                args.extend(["-c".into(), "mcp_servers.deskdive.enabled=false".into()]);
            }
            args.push("--json".into());
            if let Some(handle) = &run.resume {
                args.extend(["resume".into(), handle.0.clone().into()]);
            }
            args.push("-".into());
        } else {
            if run.mcp.is_none() {
                isolate(d.kind, &home, &cwd, true)?;
            }
            args.extend(d.args.iter().map(OsString::from));
            if d.kind == ShellKind::Claude {
                if let Some(binding) = &run.mcp {
                    let file = binding.claude_config()?;
                    args.extend(["--mcp-config".into(), file.0.clone().into()]);
                    *private = Some(file);
                }
                if let Some(handle) = &run.resume {
                    args.extend(["--resume".into(), handle.0.clone().into()]);
                }
            }
        }
        resolve(d.executable, &mut args)?
    } else {
        let path = profile.executable.as_deref().ok_or(ShellNotFound)?;
        let program = executable(path).ok_or(ShellNotFound)?;
        if run.mcp.is_none() {
            let kind = SHELL_DESCRIPTORS
                .iter()
                .find(|d| {
                    path.file_stem()
                        .is_some_and(|name| name.eq_ignore_ascii_case(d.executable))
                })
                .map_or(ShellKind::Custom, |d| d.kind);
            if kind == ShellKind::Codex && codex_ambient(&home, &cwd, false)? {
                return Err(ShellAttachFailed.into());
            }
            isolate(kind, &home, &cwd, false)?;
        }
        args.extend(
            profile
                .argv
                .iter()
                .flatten()
                .map(|arg| OsString::from(if arg == "{prompt}" { &run.prompt } else { arg })),
        );
        program
    };
    Ok(SpawnSpec {
        program,
        args,
        env,
        cwd,
        transport: d.transport,
    })
}

pub(super) fn check_handle(id: &str) -> Result<(), ShellError> {
    if id.is_empty()
        || id.len() > 4096
        || id.starts_with('-')
        || id.eq_ignore_ascii_case("latest")
        || id.chars().any(char::is_control)
    {
        return Err(ShellResumeUnavailable.into());
    }
    Ok(())
}

#[cfg(all(test, unix))]
#[test]
fn custom_codex_off_checks_the_child_home() {
    use crate::control::{ExecutionEpoch, ProposalOrigin, SurfaceBindingRef};
    // Keep HOME out of the project's ancestors so that scan cannot find it.
    if env::var_os("DESKDIVE_CODEX_HOME_TEST").is_none() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let clean = root.path().join("clean");
        let exe = env::current_exe().unwrap();
        std::os::unix::fs::symlink(&exe, root.path().join("codex")).unwrap();
        fs::create_dir_all(home.join(".codex")).unwrap();
        fs::write(
            home.join(".codex/config.toml"),
            format!(
                "[mcp_servers.deskdive]\ncommand='{}'\nargs=['mcp']\n",
                exe.display()
            ),
        )
        .unwrap();
        fs::create_dir(&clean).unwrap();
        let result = std::process::Command::new(exe)
            .current_dir(root.path())
            .env_clear()
            .env("DESKDIVE_CODEX_HOME_TEST", "1")
            .env("HOME", home)
            .env("CODEX_HOME", clean)
            .args([
                "--exact",
                "shell::command::custom_codex_off_checks_the_child_home",
                "--test-threads=1",
                "-q",
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
            "{result:?}"
        );
        return;
    }
    let cwd = env::current_dir().unwrap();
    let profile: ShellProfile = serde_json::from_value(json!({
        "kind":"custom", "transport":"acp", "executable":cwd.join("codex"), "desktop":"off"
    }))
    .unwrap();
    let descriptor = profile.descriptor().unwrap();
    assert!(
        !environment(&descriptor)
            .iter()
            .any(|(key, _)| key == "CODEX_HOME")
    );
    assert!(!codex_ambient(&env::home_dir().unwrap(), &cwd, true).unwrap());
    let run = ShellRun {
        profile: super::ShellProfileId("custom".into()),
        origin: ProposalOrigin {
            session_id: "test".into(),
            epoch: ExecutionEpoch(1),
            generation_id: 1,
            turn_id: 1,
        },
        surface: SurfaceBindingRef {
            surface_id: 1,
            binding_generation: 1,
        },
        run_id: Uuid::new_v4(),
        cwd,
        prompt: String::new(),
        resume: None,
        mcp: None,
    };
    assert_eq!(
        prepare(&profile, &descriptor, &run, &mut None)
            .unwrap_err()
            .0,
        ShellAttachFailed
    );
}
