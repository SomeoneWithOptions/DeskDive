//! Hyprland's request socket, answered from `<command>.json` in `dir`.
use std::{
    fs,
    io::{Read, Write},
    os::unix::net::UnixListener,
    path::Path,
    sync::{Arc, Mutex},
};

/// Returns every request received so far.
pub fn serve(dir: &Path, signature: &str) -> Arc<Mutex<Vec<String>>> {
    let instance = dir.join("hypr").join(signature);
    fs::create_dir_all(&instance).unwrap();
    let listener = UnixListener::bind(instance.join(".socket.sock")).unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let (dir, seen) = (dir.to_owned(), requests.clone());
    std::thread::spawn(move || {
        while let Ok((mut stream, _)) = listener.accept() {
            let mut request = [0; 256];
            let size = stream.read(&mut request).unwrap();
            let request = std::str::from_utf8(&request[..size]).unwrap();
            seen.lock().unwrap().push(request.to_owned());
            let commands = request.strip_prefix("[[BATCH]]").unwrap_or(request);
            let replies: Vec<_> = commands
                .split(';')
                .map(|command| {
                    let name = command.strip_prefix("j/").unwrap();
                    fs::read_to_string(dir.join(format!("{name}.json")))
                        .unwrap_or_else(|_| "unknown request".into())
                })
                .collect();
            let _ = stream.write_all(replies.join("\n\n\n").as_bytes());
        }
    });
    requests
}
