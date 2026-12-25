use super::*;
use futures::FutureExt;
use tokio::sync::watch;

#[tokio::test]
async fn live_requires_registered_escape_and_loss_precedes_the_error() {
    let dir = tempfile::tempdir().unwrap();
    let (health, observer) = watch::channel(MonitorHealth::Disabled);
    assert!(monitored(&health).next().now_or_never().is_none());
    assert_eq!(*observer.borrow(), MonitorHealth::Disabled);
    health.send_replace(MonitorHealth::Starting);
    assert_eq!(*observer.borrow(), MonitorHealth::Starting);
    let mut failed = monitor_in(dir.path(), evdev, health.clone());
    assert_eq!(*observer.borrow(), MonitorHealth::Lost);
    assert!(matches!(
        failed.next().await,
        Some(Err(DesktopError::Unavailable(_)))
    ));

    let listener = std::os::unix::net::UnixListener::bind(dir.path().join("event1")).unwrap();
    let open = |path: &Path| {
        let socket = std::os::unix::net::UnixStream::connect(path)?;
        socket.set_nonblocking(true)?;
        Ok(Some(Device {
            file: std::os::fd::OwnedFd::from(socket).into(),
            group: "test".into(),
            escape: true,
            buttons_only: false,
            touch: None,
        }))
    };
    let mut input = monitor_in(dir.path(), open, health.clone());
    assert_eq!(*observer.borrow(), MonitorHealth::Live);
    drop(listener.accept().unwrap());
    let error = tokio::time::timeout(Duration::from_secs(2), input.next())
        .await
        .unwrap();
    assert_eq!(*observer.borrow(), MonitorHealth::Lost);
    assert!(matches!(error, Some(Err(DesktopError::Backend(_)))));
    assert!(input.next().await.is_none());
    let restarted = monitor_in(dir.path(), open, health);
    assert_eq!(*observer.borrow(), MonitorHealth::Live);
    drop(restarted);
    assert_eq!(*observer.borrow(), MonitorHealth::Lost);
}
