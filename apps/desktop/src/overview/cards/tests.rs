use crate::evaluation;
use caelum_core::application::Provider;
use rune::{Env, Runtime};

fn frames(rt: &mut Runtime<crate::Workspace>, count: usize) {
    for _ in 0..count {
        rt.frame(1.0 / 60.0);
    }
}

fn remote_rows(rt: &Runtime<crate::Workspace>) -> usize {
    rt.elements()
        .iter()
        .filter(|element| {
            !element.exiting
                && element.key.as_deref().is_some_and(|key| {
                    key.starts_with("overview-boat-") || key.starts_with("overview-ssh-")
                })
        })
        .count()
}

#[test]
fn populated_machine_and_usage_rows_fit_inside_their_cards() {
    for (width, height) in [
        (610.0, 620.0),
        (748.0, 620.0),
        (800.0, 620.0),
        (1280.0, 1000.0),
    ] {
        let mut state = evaluation::design();
        evaluation::scene(&mut state, "conversation-overview");
        let mut rt = Runtime::new(
            state,
            crate::spec().view,
            (width, height),
            Env::new(true, 1.0),
        );
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
        let (x, y) = rt.find("overview-tab-activity").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..10 {
            rt.frame(1.0 / 60.0);
        }
        let elements = rt.elements();
        let pane = rt.presented("main-pane").unwrap().0;
        if width >= 800. {
            let machines = rt.presented("overview-machines").unwrap().0;
            let allowances = rt.presented("overview-allowances").unwrap().0;
            assert_eq!(machines[1], allowances[1]);
            assert!(machines[0] + machines[2] <= allowances[0]);
        }
        for key in ["overview-card-machines", "overview-card-usage"] {
            let body = elements
                .iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap();
            let parent = body.path.rsplit_once('/').unwrap().0;
            let [x, y, w, h] = elements.iter().find(|e| e.path == parent).unwrap().rect;
            assert!(
                x >= pane[0] - 1.0 && x + w <= pane[0] + pane[2] + 1.0,
                "{key} at {width}"
            );
            let rows: Vec<_> = elements
                .iter()
                .filter(|e| {
                    e.path
                        .rsplit_once('/')
                        .is_some_and(|(path, _)| path == body.path)
                })
                .collect();
            assert_eq!(rows.len(), 3, "{key} at {width}");
            let mut bottom = y;
            for row in rows {
                let [rx, ry, rw, rh] = row.rect;
                assert!(
                    rh >= 16.0 && ry >= bottom - 1.0 && ry + rh <= y + h + 1.0,
                    "{row:?} at {width}"
                );
                assert!(
                    rx >= x - 1.0 && rx + rw <= x + w + 1.0,
                    "{row:?} at {width}"
                );
                bottom = ry + rh;
            }
        }
        assert!(
            elements
                .iter()
                .any(|e| e.text.as_deref() == Some("Last 36%"))
        );
    }
}

#[test]
fn saved_ssh_host_is_listed_once_and_opens_its_folder_chooser() {
    let mut state = evaluation::design();
    evaluation::scene(&mut state, "conversation-overview");
    crate::live::live_mut(&mut state)
        .app
        .remote
        .saved
        .checkouts
        .clear();
    let mut rt = Runtime::new(
        state,
        crate::spec().view,
        (1280.0, 1000.0),
        Env::new(true, 1.0),
    );
    frames(&mut rt, 30);
    let (x, y) = rt.find("overview-tab-activity").unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frames(&mut rt, 10);
    let mut id = String::new();
    rt.update(|s, _| {
        id = crate::live::live_mut(s)
            .app
            .save_ssh_machine(None, "dev-box", "dev@10.0.0.8", Some(2222))
            .unwrap();
    });
    frames(&mut rt, 10);

    let row = format!("overview-ssh-{id}");
    assert!(rt.find(&row).is_some());
    assert_eq!(remote_rows(&rt), 1);
    let elements = rt.elements();
    assert!(!elements.iter().any(|element| {
        !element.exiting && element.text.as_deref() == Some("Add remote VM…")
    }));
    assert!(elements.iter().any(|element| {
        !element.exiting && element.text.as_deref() == Some("dev@10.0.0.8:2222")
    }));
    assert!(
        elements
            .iter()
            .any(|element| { !element.exiting && element.text.as_deref() == Some("SSH") })
    );

    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        l.app
            .register_ssh_checkout(&id, "/srv/project", Provider::Codex)
            .unwrap();
        l.app
            .register_ssh_checkout(&id, "/srv/other", Provider::Codex)
            .unwrap();
    });
    frames(&mut rt, 10);
    assert_eq!(remote_rows(&rt), 1);

    let (x, y) = rt.find(&row).unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frames(&mut rt, 15);
    assert!(rt.find("ssh-checkout-path").is_some());
    assert!(rt.find("ssh-create-checkout").is_some());
}

#[test]
fn host_beyond_the_two_row_limit_can_be_focused_scrolled_to_and_clicked() {
    let mut state = evaluation::design();
    evaluation::scene(&mut state, "conversation-overview");
    let mut rt = Runtime::new(
        state,
        crate::spec().view,
        (1280.0, 1000.0),
        Env::new(true, 1.0),
    );
    frames(&mut rt, 30);
    let (x, y) = rt.find("overview-tab-activity").unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frames(&mut rt, 10);
    let mut id = String::new();
    rt.update(|s, _| {
        id = crate::live::live_mut(s)
            .app
            .save_ssh_machine(None, "zz-host", "dev@zz-host.example", None)
            .unwrap();
    });
    frames(&mut rt, 10);

    let row = format!("overview-ssh-{id}");
    assert!(rt.find(&row).is_some());
    assert_eq!(remote_rows(&rt), 3);
    let viewport = rt
        .elements()
        .into_iter()
        .find(|element| {
            !element.exiting && element.key.as_deref() == Some("overview-machines-remotes")
        })
        .unwrap();
    assert!(viewport.rect[3] <= 60.0 + 1.0, "{viewport:?}");

    rt.update(|_, tx| {
        tx.focus(&row, true);
        tx.scroll_into_view(&row);
    });
    frames(&mut rt, 15);
    let host = rt
        .elements()
        .into_iter()
        .find(|element| !element.exiting && element.key.as_deref() == Some(&row))
        .unwrap();
    assert!(host.focused, "{host:?}");
    assert!(host.visible[3] >= host.rect[3] - 1.0, "{host:?}");

    let (x, y) = rt.find(&row).unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frames(&mut rt, 15);
    assert!(rt.find("ssh-checkout-path").is_some());
    assert!(rt.find("ssh-create-checkout").is_some());
}
