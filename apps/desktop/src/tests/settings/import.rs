use super::*;
use caelum_core::application::{Task, TaskReply};

#[test]
fn importing_preferences_updates_only_clean_storage_edits_in_the_current_visit() {
    let mut rt = live_runtime();
    let l = crate::live::live_mut(&mut rt.state);
    l.app.preferences.worktree_directory = "/old".into();
    crate::settings::open_to(l, crate::settings::Page::About);
    for (directory, expected) in [("/first", "/first"), ("/second", "/draft")] {
        l.app.task(Task::ImportSettings {
            path: "legacy.json".into(),
        });
        let (id, _) = l
            .app
            .commands()
            .into_iter()
            .find(|(_, cmd)| matches!(cmd, Command::Task(Task::ImportSettings { .. })))
            .unwrap();
        let mut preferences = l.app.preferences.clone();
        preferences.worktree_directory = directory.into();
        l.apply(Event::Completed(
            id,
            Ok(Reply::Task(TaskReply::Preferences(Box::new(preferences)))),
        ));
        assert_eq!(l.app.preferences.worktree_directory, directory);
        assert_eq!(l.panels.directory.text, expected);
        l.panels.directory.replace_text("/draft");
    }
}
