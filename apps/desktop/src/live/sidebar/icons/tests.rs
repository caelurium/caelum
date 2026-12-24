use super::*;
use std::fs;

const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 4">
    <rect width="8" height="4" fill="red"/></svg>"#;
const PNG: &[u8] = include_bytes!("../../../../assets/icon.png");

#[test]
fn app_icon_fills_the_retina_tile_and_keeps_its_rounded_corners() {
    let (w, h, rgba) = decode(PNG).unwrap().to_rgba().unwrap();
    assert_eq!([w, h], [40, 40]);
    let alpha = |x: usize, y: usize| rgba[(y * 40 + x) * 4 + 3];
    for (x, y) in [(0, 20), (20, 0), (39, 20), (20, 39)] {
        assert_eq!(alpha(x, y), 255);
    }
    assert_eq!(alpha(0, 0), 0);
}

#[test]
fn trim_removes_only_shared_transparent_padding() {
    let mut rgba = vec![0; 7 * 7 * 4];
    rgba[(3 * 7 + 3) * 4 + 3] = 255;
    rgba[(3 * 7 + 5) * 4 + 3] = 1;
    assert_eq!(trim_square(7, &mut rgba), Some(5));
    assert_eq!(rgba.len(), 5 * 5 * 4);
    assert_eq!(rgba[(2 * 5 + 2) * 4 + 3], 255);
    assert_eq!(rgba[(2 * 5 + 4) * 4 + 3], 1);
}

#[test]
fn first_valid_web_icon_wins_then_native_then_html() {
    let dir = tempfile::tempdir().unwrap();
    let project = Project::open(dir.path()).unwrap();
    let root = project.path();
    let size = || discover(&project).unwrap().size().unwrap();
    fs::write(
        root.join("index.html"),
        "<link href='/custom.svg?v=2' rel='shortcut icon'>",
    )
    .unwrap();
    fs::write(root.join("custom.svg"), SVG).unwrap();
    assert_eq!(size(), [40, 20]);

    fs::create_dir_all(root.join("apps/desktop/assets")).unwrap();
    fs::write(root.join("apps/desktop/assets/icon.png"), PNG).unwrap();
    assert_eq!(size(), [40, 40]);
    fs::create_dir(root.join("public")).unwrap();
    fs::write(root.join("public/favicon.svg"), SVG).unwrap();
    assert_eq!(size(), [40, 20]);
    fs::create_dir(root.join("app")).unwrap();
    fs::write(root.join("app/icon.png"), PNG).unwrap();
    assert_eq!(size(), [40, 40]);
    fs::write(root.join("app/icon.svg"), SVG).unwrap();
    assert_eq!(size(), [40, 20]);
}

#[test]
fn icon_links_accept_local_site_paths_in_either_attribute_order() {
    let html = r#"
        <!-- <link rel="icon" href="comment.svg"> -->
        <script>const tag = '<link rel="icon" href="script.svg">'</script>
        <link rel="apple-touch-icon" href="touch.png">
        <link rel="stylesheet" data-rel="icon" href="theme.css">
        <link href="./brand/mark.webp#one" type="image/webp" REL = 'Shortcut  ICON' />
        <LINK rel=icon
              href='/icons/favicon.ico?cache=1'>
        <link rel="icon" href=logo.jpeg>
        <!-- <link rel="icon" href="unfinished.svg">
    "#;
    assert_eq!(
        icon_links(html).collect::<Vec<_>>(),
        ["./brand/mark.webp", "icons/favicon.ico", "logo.jpeg"]
    );
}

#[test]
fn icon_links_reject_urls_and_parent_paths() {
    for path in [
        "http://example.com/a.png",
        "HTTPS://example.com/a.png",
        "//example.com/a.ico",
        "file:///tmp/icon.png",
        "data:image/png;base64,AAAA",
        "../bad.svg",
        "/a/../bad.svg",
        "a/%2e%2e/bad.svg",
        r"..\bad.svg",
        r"\\server\share\bad.svg",
        "",
    ] {
        let html = format!("<link rel='icon' href='{path}'>");
        assert_eq!(icon_links(&html).next(), None, "{path}");
    }
}

#[test]
fn invalid_files_and_late_links_leave_the_monogram_until_a_valid_candidate() {
    let dir = tempfile::tempdir().unwrap();
    let project = Project::open(dir.path()).unwrap();
    let root = project.path();
    assert!(discover(&project).is_none());
    fs::write(root.join("favicon.ico"), b"\0\0\x01\0").unwrap();
    fs::write(root.join("icon.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    fs::write(root.join("icon.svg"), "<svg><broken").unwrap();
    fs::write(root.join("logo.svg"), SVG.replace("red", "none")).unwrap();
    let oversized = root.join("logo.png");
    fs::write(&oversized, PNG).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(oversized)
        .unwrap()
        .set_len(MAX_ICON + 1)
        .unwrap();
    let link = "<link rel='icon' href='good.svg'>";
    fs::write(root.join("good.svg"), SVG).unwrap();
    fs::write(
        root.join("index.html"),
        format!("{}{link}", " ".repeat(MAX_HTML as usize)),
    )
    .unwrap();
    assert!(discover(&project).is_none());
    fs::write(
        root.join("index.html"),
        format!("<link rel=icon href='icon.png'>{link}"),
    )
    .unwrap();
    assert_eq!(discover(&project).unwrap().size(), Some([40, 20]));
}

#[cfg(unix)]
#[test]
fn symlinks_cannot_escape_the_project_through_candidates_html_or_links() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir(&root).unwrap();
    let project = Project::open(&root).unwrap();
    fs::write(dir.path().join("outside.svg"), SVG).unwrap();
    symlink("../outside.svg", root.join("icon.svg")).unwrap();
    symlink("../outside.svg", root.join("link.svg")).unwrap();
    fs::write(root.join("index.html"), "<link rel=icon href='link.svg'>").unwrap();
    assert!(discover(&project).is_none());
    fs::write(root.join("link-in-project.svg"), SVG).unwrap();
    fs::write(
        dir.path().join("outside.html"),
        "<link rel=icon href='link-in-project.svg'>",
    )
    .unwrap();
    fs::remove_file(root.join("index.html")).unwrap();
    symlink("../outside.html", root.join("index.html")).unwrap();
    assert!(discover(&project).is_none());
}

#[test]
fn linked_jpeg_webp_and_ico_are_decoded() {
    // Two 2x2 solid-colour fixtures: lossless WebP and a 32-bit ICO DIB.
    let webp =
        b"RIFF\x1e\0\0\0WEBPVP8L\x11\0\0\0/\x01@\0\0\x07P\xc2\x92U\xb9\xff\x81\x88\xe8\x7f\0\0";
    let ico = b"\0\0\x01\0\x01\0\x02\x02\0\0\0\0 \x008\0\0\0\x16\0\0\0\
                (\0\0\0\x02\0\0\0\x04\0\0\0\x01\0 \0\0\0\0\0\x10\0\0\0\
                \xc4\x0e\0\0\xc4\x0e\0\0\0\0\0\0\0\0\0\0\
                \xca\x84d\xff\xca\x84d\xff\xca\x84d\xff\xca\x84d\xff";
    let dir = tempfile::tempdir().unwrap();
    let project = Project::open(dir.path()).unwrap();
    for (path, bytes) in [
        (
            "brand.jpg",
            crate::home::backgrounds::DEFAULT_DARK_THUMBNAIL,
        ),
        ("brand.webp", webp.as_slice()),
        ("brand.ico", ico.as_slice()),
    ] {
        fs::write(dir.path().join(path), bytes).unwrap();
        fs::write(
            dir.path().join("index.html"),
            format!("<link rel=icon href='{path}'>"),
        )
        .unwrap();
        assert!(discover(&project).is_some(), "{path}");
    }
}

#[test]
fn canonical_aliases_share_decoded_icons_and_misses() {
    let mut roots = HashMap::new();
    for found in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_str().unwrap();
        let icon = dir.path().join("icon.svg");
        if found {
            fs::write(&icon, SVG).unwrap();
        }
        let first = lookup(&mut roots, path);
        assert_eq!(first.is_some(), found);
        if found {
            fs::remove_file(icon).unwrap();
        } else {
            fs::write(icon, SVG).unwrap();
        }
        fs::create_dir(dir.path().join("sub")).unwrap();
        let again = lookup(&mut roots, &format!("{path}/sub/.."));
        assert_eq!(first.as_ref().map(Image::id), again.as_ref().map(Image::id));
    }
}

#[test]
fn only_the_local_root_is_requested_once_across_worktrees_and_polls() {
    let (send, wake) = mpsc::channel();
    let mut cache = Cache::default();
    cache.start(Arc::new(move || send.send(()).unwrap()));
    let mut app = Workspace::default();
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("icon.svg"), SVG).unwrap();
    let root = dir.path().to_str().unwrap();
    let linked = "/worktrees/example";
    let remote = [
        "boat://checkout/one",
        "ssh://checkout/two",
        "//host/project",
    ];
    let project = |path: &str| caelum_protocol::ProjectInfo {
        name: "Example".into(),
        path: path.into(),
    };
    for path in remote {
        app.projects.push(project(path));
        app.project_roots.insert(path.into(), root.into());
    }
    assert!(!cache.sync(&app));
    assert!(
        cache.entries.is_empty(),
        "remote sources must not be queued"
    );

    app.project_roots.insert(linked.into(), root.into());
    app.projects.extend([project(linked), project(root)]);
    let changed = cache.sync(&app);
    wake.recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    assert!(cache.sync(&app) || changed);
    assert_eq!(cache.entries.len(), 1);
    assert!(cache.get(&app, root).is_some());
    assert!(cache.get(&app, linked).is_some());
    assert!(!cache.sync(&app));
    for path in remote {
        assert!(cache.get(&app, path).is_none());
    }
}
