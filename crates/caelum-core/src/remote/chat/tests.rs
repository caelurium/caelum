use super::*;

#[test]
fn recent_chat_keeps_newest_200_messages_and_64_kib_of_text() {
    let mut chat = RecentChat::default();
    for index in 0..200 {
        assert!(chat.push(Message::User(index.to_string())));
    }
    assert!(!chat.push(Message::User("201".into())));
    let chat = chat.finish(false);
    assert!(chat.clipped);
    assert_eq!(chat.messages.len(), 200);
    assert_eq!(chat.messages.first(), Some(&Message::User("199".into())));
    assert_eq!(chat.messages.last(), Some(&Message::User("0".into())));

    let full = "x".repeat(64 * 1024);
    let mut chat = RecentChat::default();
    assert!(chat.push(Message::User(full.clone())));
    assert!(!chat.push(Message::User("over budget".into())));
    let chat = chat.finish(false);
    assert!(chat.clipped);
    assert_eq!(chat.messages, [Message::User(full)]);
}
