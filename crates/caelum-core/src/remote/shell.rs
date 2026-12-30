//! Shell literal formatting for the single command string sent to Boat and SSH.
//! Arguments are quoted independently, including empty strings and embedded quotes.

pub(in crate::remote) fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub(in crate::remote) fn quote_args<'a>(args: impl IntoIterator<Item = &'a str>) -> String {
    args.into_iter().map(quote).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_round_trip_through_one_shell_command() {
        let args = [
            "",
            "it's 'quoted'",
            "say \"hello\"",
            "two\nlines",
            "$(echo expanded)",
            "`echo expanded`",
            "a; echo injected",
            "雪",
            "\\",
            "'",
        ];
        let command = format!("printf '%s\\0' {}", quote_args(args));
        let output = std::process::Command::new("sh")
            .args(["-c", &command])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, format!("{}\0", args.join("\0")).as_bytes());
    }
}
