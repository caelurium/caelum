use crate::evaluation;
use rune::{Env, Runtime};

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
        let (x, y) = rt.find("overview-summary-toggle").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..10 {
            rt.frame(1.0 / 60.0);
        }
        let elements = rt.elements();
        let pane = rt.presented("main-pane").unwrap().0;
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
