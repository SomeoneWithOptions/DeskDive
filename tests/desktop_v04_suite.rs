use deskdive::desktop::*;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn primary() -> MonitorInfo {
    MonitorInfo {
        id: "4K".into(),
        bounds: Rect {
            x: -3840,
            y: -240,
            width: 3840,
            height: 2160,
        },
        scale_factor: 1.5,
        primary: true,
        work_area: None,
    }
}

#[tokio::test]
async fn retained_4k_ids_resolve_after_pixel_eviction() {
    let display = primary();
    let d = FakeDesktop::with_monitors(vec![display.clone()]).unwrap();
    let mut buffers = Vec::new();
    for _ in 0..17 {
        let obs = d
            .observe(CaptureRequest {
                monitor_id: Some(display.id.clone()),
                max_size: None,
            })
            .await
            .unwrap();
        buffers.push(Arc::downgrade(&obs.frame));
        drop(obs);
        let bytes: usize = buffers
            .iter()
            .filter_map(|f| f.upgrade())
            .map(|f| f.as_raw().capacity())
            .sum();
        assert!(bytes <= FRAME_HISTORY_BYTES);
    }
    let history = d.observation_metadata();
    assert_eq!(history.len(), 16);
    assert_eq!(history[0].observation_id, 2);
    assert_eq!(history[15].observation_id, 17);
    assert!(buffers[1].upgrade().is_none());
    assert_eq!(d.observations().len(), 2);
    for meta in history {
        assert_eq!(meta.monitor_id.as_deref(), Some("4K"));
        assert_eq!(meta.bounds, display.bounds);
        assert_eq!(meta.frame_size, (3840, 2160));
        assert_eq!(meta.monitors, std::slice::from_ref(&display));
        d.apply(
            meta.observation_id,
            Primitive::Move {
                point: NormPoint { x: 1., y: 1. },
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();
    }
    let obs = d.observe(Default::default()).await.unwrap();
    assert_eq!(obs.pointer.unwrap().point, NormPoint { x: 1., y: 1. });
}

#[tokio::test]
async fn oversized_single_frame_is_returned_but_never_cached() {
    let mut display = primary();
    display.bounds.width = 8192;
    let d = FakeDesktop::with_monitors(vec![display]).unwrap();
    let obs = d.observe(Default::default()).await.unwrap();
    assert!(obs.frame.as_raw().len() > FRAME_HISTORY_BYTES);
    assert_eq!(Arc::strong_count(&obs.frame), 1);
    assert_eq!(
        d.observation_metadata()[0].observation_id,
        obs.observation_id
    );
}

#[test]
fn mixed_scale_physical_input_round_trips_on_each_display() {
    let left = primary();
    assert_eq!(left.logical_bounds().width, 2560);
    assert_eq!(left.virtual_origin(), (-3840, -240));
    let right = MonitorInfo {
        id: "HD".into(),
        bounds: Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        },
        scale_factor: 1.,
        primary: false,
        work_area: None,
    };
    let map = CoordinateMapper::new(vec![left, right]).unwrap();
    let desktop = map.bounds(None).unwrap();
    for (id, x, expected) in [("4K", 1001., -2338), ("HD", 1001., 1001)] {
        let point = map
            .from_logical(
                Some(id),
                &LogicalPoint {
                    monitor_id: id.into(),
                    x,
                    y: 400.,
                },
            )
            .unwrap();
        let (pixel, _) = map.to_physical(Some(id), point).unwrap();
        let absolute = win32_plan::absolute(pixel, desktop.x, desktop.width).unwrap();
        let landed = desktop.x + (absolute * desktop.width as i32 / 65536);
        assert!(landed.abs_diff(expected) <= 1);
    }
}

#[test]
fn blank_frames_ignore_alpha_and_end_at_the_first_drawn_pixel() {
    use deskdive::frame::is_blank;
    for alpha in [0, 255] {
        let mut image = image::RgbaImage::from_pixel(64, 32, image::Rgba([0, 0, 0, alpha]));
        assert!(is_blank(&image));
        image.put_pixel(63, 31, image::Rgba([0, 1, 0, alpha]));
        assert!(!is_blank(&image));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn gnome_xwayland_blank_diagnostic_ignores_alpha_and_normal_x11() {
    let mut image = image::RgbaImage::from_pixel(64, 32, image::Rgba([0, 0, 0, 255]));
    let hint = X11Desktop::blank_capture_diagnostic(&image, true).unwrap();
    assert!(hint.contains("--session wayland") && hint.contains("portal") && hint.contains("Xorg"));
    assert!(X11Desktop::blank_capture_diagnostic(&image, false).is_none());
    image.put_pixel(63, 31, image::Rgba([0, 0, 1, 255]));
    assert!(X11Desktop::blank_capture_diagnostic(&image, true).is_none());
}

#[test]
fn windows_layout_keys_and_shell_destinations() {
    use win32_plan::*;
    for vk in [0x27, 0x25, 0x26, 0x28, 0x24, 0x23, 0x2d, 0x2e, 0x21, 0x22] {
        assert!(is_extended_key(vk, 0));
    }
    assert!(!is_extended_key(0x62, 0x50)); // Keypad 2
    assert_eq!(symbol_keys(0x0131, |_| false).unwrap(), [0x10, 0x31]);
    assert_eq!(symbol_keys(0x0645, |_| false).unwrap(), [0x11, 0xa5, 0x45]);
    assert_eq!(symbol_keys(0x0645, |vk| vk == 0x11).unwrap(), [0xa5, 0x45]);
    assert!(symbol_keys(-1, |_| false).is_none());
    assert_eq!(
        app_target(r#""C:\Program Files\Tools\Editor.exe""#).unwrap(),
        AppTarget::Executable(r"C:\Program Files\Tools\Editor.exe")
    );
    let apps = [StartApp {
        name: "Photos".into(),
        id: "Example.Photos_abc!App".into(),
    }];
    let id = start_app("Photos", &apps).unwrap();
    assert_eq!(start_path(id), r"shell:AppsFolder\Example.Photos_abc!App");
}

fn win32_window(id: &str, title: &str, exe: &str) -> FocusCandidate {
    FocusCandidate {
        id: id.into(),
        title: title.into(),
        app: Some(exe.into()),
        class: Some("Chrome_WidgetWin_1".into()),
    }
}

#[test]
fn exact_window_id_wins_even_when_another_window_title_matches_it() {
    use focus::pick_focus_window;

    let windows = [
        win32_window("0x10", "New Tab", "chrome.exe"),
        win32_window("0x2a", "New Tab", "chrome.exe"),
        win32_window("0x30", "0x2a", "chrome.exe"),
    ];
    assert_eq!(
        pick_focus_window(&windows, "New Tab"),
        FocusMatch::Ambiguous(vec![&windows[0], &windows[1]])
    );
    assert_eq!(
        pick_focus_window(&windows, "0X2A"),
        FocusMatch::Unique(&windows[1])
    );
}

#[test]
fn failed_window_enumeration_discards_partial_results() {
    let result = win32_plan::enumerate_windows(|windows| {
        windows.push(win32_window("0x2a", "New Tab", "chrome.exe"));
        0
    });
    assert!(
        matches!(result, Err(DesktopError::Backend(message)) if message.contains("EnumWindows"))
    );
    assert!(win32_plan::enumerate_windows(|_| 1).unwrap().is_empty());
}

#[test]
fn window_activation_requires_acceptance_and_the_exact_foreground_hwnd() {
    use win32_plan::activation_result;

    assert!(activation_result(0x2a, true, 0x2a).unwrap());
    assert!(matches!(
        activation_result(0x2a, false, 0x10),
        Err(DesktopError::Backend(message)) if message.contains("SetForegroundWindow")
    ));
    assert!(matches!(
        activation_result(0x2a, true, 0x10),
        Err(DesktopError::Backend(message)) if message.contains("0x2a") && message.contains("0x10")
    ));
    assert!(matches!(
        activation_result(0x2a, true, 0),
        Err(DesktopError::Backend(_))
    ));
    assert!(matches!(
        activation_result(0, true, 0),
        Err(DesktopError::InvalidInput(_))
    ));
}

#[test]
fn browser_names_find_registered_executables_and_keep_path_precedence() {
    use win32_plan::executable;

    let dir = tempfile::tempdir().unwrap();
    for (name, exe) in [
        ("Google Chrome", "chrome.exe"),
        ("Edge", "msedge.exe"),
        ("MICROSOFT EDGE", "msedge.exe"),
        ("Mozilla Firefox", "firefox.exe"),
        ("Brave Browser", "brave.exe"),
    ] {
        let path = dir.path().join(exe);
        std::fs::write(&path, []).unwrap();
        assert_eq!(
            executable(name, &[], |key| (key == exe).then(|| path.clone())),
            Some(path.clone()),
            "{name}"
        );
        assert_eq!(
            executable(name, &[dir.path().to_owned()], |_| panic!("PATH wins")),
            Some(path)
        );
    }
    assert_eq!(
        executable("Edge Tools", &[], |key| {
            assert_eq!(key, "Edge Tools.exe");
            None
        }),
        None
    );
}

fn entry(name: &str, id: &str) -> win32_plan::StartApp {
    win32_plan::StartApp {
        name: name.into(),
        id: id.into(),
    }
}

#[test]
fn browser_start_entries_do_not_match_unrelated_substrings() {
    use win32_plan::start_app;

    let apps = [
        entry("Chrome Remote Desktop", "Remote"),
        entry("Knowledge Base", "Notes"),
        entry("Google Chrome", "ChromeStable"),
        entry("Microsoft Edge", "MSEdge"),
    ];
    assert_eq!(start_app("Chrome", &apps[..2]), None);
    assert_eq!(start_app("Edge", &apps[..2]), None);
    assert_eq!(start_app("Chrome", &apps), Some("ChromeStable"));
    assert_eq!(start_app("Edge", &apps), Some("MSEdge"));
    assert_eq!(start_app("msedge.exe", &apps), Some("MSEdge"));
}

#[test]
fn installed_browsers_require_files_in_standard_install_directories() {
    use win32_plan::installed_browser;

    let dir = tempfile::tempdir().unwrap();
    let roots =
        ["LocalAppData", "Program Files", "Program Files (x86)"].map(|name| dir.path().join(name));
    for (name, root, relative) in [
        ("Chrome", 0, "Google/Chrome/Application/chrome.exe"),
        ("Microsoft Edge", 2, "Microsoft/Edge/Application/msedge.exe"),
        ("Firefox.exe", 1, "Mozilla Firefox/firefox.exe"),
        (
            "Brave",
            0,
            "BraveSoftware/Brave-Browser/Application/brave.exe",
        ),
        ("Vivaldi", 0, "Vivaldi/Application/vivaldi.exe"),
    ] {
        let file = roots[root].join(relative);
        let directory = roots[(root + 1) % roots.len()].join(relative);
        std::fs::create_dir_all(directory).unwrap();
        assert_eq!(installed_browser(name, roots.clone()), None);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, []).unwrap();
        assert_eq!(installed_browser(name, roots.clone()), Some(file), "{name}");
    }
    for name in [
        "Copilot",
        "Edge Copilot",
        "Chrome Beta",
        "chrome --new-window",
    ] {
        assert_eq!(installed_browser(name, roots.clone()), None, "{name}");
    }
}

#[test]
fn copilot_variants_require_a_unique_name_or_registered_id() {
    use win32_plan::{resolve_start_app, start_app};

    let standalone = "Microsoft.Copilot_8wekyb3d8bbwe!App";
    let office = "Microsoft.MicrosoftOfficeHub_8wekyb3d8bbwe!Microsoft.MicrosoftOfficeHub";
    let edge = "MSEdge._crx_copilot";
    let apps = [
        entry("Copilot", standalone),
        entry("Microsoft 365 Copilot", office),
        entry("Copilot in Microsoft Edge", edge),
    ];
    assert_eq!(start_app("Copilot", &apps), None);
    assert!(matches!(
        resolve_start_app("Copilot", &apps),
        Err(DesktopError::InvalidInput(reason)) if reason.contains("Ambiguous")
    ));
    assert_eq!(resolve_start_app("Missing", &apps).unwrap(), None);
    assert_eq!(start_app("Microsoft 365 Copilot", &apps), Some(office));
    assert_eq!(start_app("Copilot in Microsoft Edge", &apps), Some(edge));
    assert_eq!(start_app("Microsoft Edge", &apps), None);
    assert_eq!(start_app("copilot", &apps[..1]), Some(standalone));

    let same_name = [entry("Copilot", edge), entry("Copilot", standalone)];
    assert_eq!(start_app("copilot", &same_name), None);
    for id in [standalone, edge] {
        assert_eq!(start_app(&id.to_lowercase(), &same_name), Some(id));
    }
}

#[test]
fn launch_candidates_preserve_hwnds_and_require_matching_processes() {
    use win32_plan::pick_launch_window;

    let windows = [
        win32_window("0x11", "Google Chrome", "msedge.exe"),
        win32_window("0x22", "Copilot", "CHROME.EXE"),
        win32_window("0x33", "Copilot", "Copilot.exe"),
        win32_window("0x44", "Copilot", "chrome.exe"),
    ];
    assert_eq!(
        pick_launch_window(&windows[..1], "Chrome").unwrap(),
        FocusMatch::None
    );
    assert_eq!(
        pick_launch_window(&windows, "Edge").unwrap(),
        FocusMatch::Unique(&windows[0])
    );
    assert_eq!(
        pick_launch_window(&windows, "Copilot").unwrap(),
        FocusMatch::Unique(&windows[2])
    );
    assert_eq!(
        pick_launch_window(&windows[..3], "Google Chrome").unwrap(),
        FocusMatch::Unique(&windows[1])
    );
    assert_eq!(
        pick_launch_window(&windows, r"C:\Apps\chrome.exe").unwrap(),
        FocusMatch::Ambiguous(vec![&windows[1], &windows[3]])
    );
}

#[test]
fn cold_browser_launch_ignores_titles_and_shared_classes_until_the_process_appears() {
    use win32_plan::pick_launch_window;

    for (target, exe) in [
        ("Google Chrome", "chrome.exe"),
        ("Microsoft Edge", "msedge.exe"),
    ] {
        let mut unknown = win32_window("0x10", target, exe);
        unknown.app = None;
        let windows = [
            unknown,
            win32_window("0x11", target, "electron.exe"),
            win32_window("0x12", "New Tab", exe),
            win32_window("0x13", target, exe),
        ];
        assert_eq!(
            pick_launch_window(&windows[..2], target).unwrap(),
            FocusMatch::None
        );
        assert_eq!(
            pick_launch_window(&windows[..3], target).unwrap(),
            FocusMatch::Unique(&windows[2])
        );
        assert_eq!(
            pick_launch_window(&windows, target).unwrap(),
            FocusMatch::Ambiguous(vec![&windows[2], &windows[3]])
        );
    }
}

#[test]
fn a_copilot_start_entry_does_not_identify_a_browser_window() {
    use win32_plan::{pick_launch_window, resolve_start_app};

    let apps = [
        entry("Copilot in Microsoft Edge", "MSEdge._crx_copilot"),
        entry("Microsoft 365 Copilot", "OfficeHub!App"),
    ];
    assert!(matches!(
        resolve_start_app("Copilot", &apps),
        Err(DesktopError::InvalidInput(_))
    ));
    let windows = [win32_window(
        "0x30",
        "Copilot in Microsoft Edge",
        "msedge.exe",
    )];
    let id = resolve_start_app(&apps[0].name, &apps).unwrap().unwrap();
    for target in ["Copilot", &apps[0].name, id] {
        assert_eq!(
            pick_launch_window(&windows, target).unwrap(),
            FocusMatch::None
        );
    }
}
