//! Both Boat and SSH send a single shell command. Format literal arguments
//! directly into that command, including empty arguments and embedded quotes.
use std::fmt;

pub(super) fn quote(value: &str) -> impl fmt::Display + '_ {
    fmt::from_fn(move |f| {
        f.write_str("'")?;
        let mut rest = value;
        while let Some((head, tail)) = rest.split_once('\'') {
            f.write_str(head)?;
            f.write_str("'\\''")?;
            rest = tail;
        }
        f.write_str(rest)?;
        f.write_str("'")
    })
}

pub(super) fn quote_args<'a>(
    args: impl Iterator<Item = &'a str> + Clone + 'a,
) -> impl fmt::Display + 'a {
    fmt::from_fn(move |f| {
        for (i, arg) in args.clone().enumerate() {
            if i != 0 {
                f.write_str(" ")?;
            }
            write!(f, "{}", quote(arg))?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_round_trip_through_one_shell_command() {
        let args = [
            "",
            "it's 'quoted'",
            "two\nlines",
            "$(echo expanded)",
            "雪",
            "\\",
            "'",
        ];
        let command = format!("printf '%s\\0' {}", quote_args(args.into_iter()));
        let output = std::process::Command::new("sh")
            .args(["-c", &command])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, format!("{}\0", args.join("\0")).as_bytes());
    }
}
