//! The shell a local checkout terminal starts.
//!
//! It is not always the inherited `SHELL`: a Unix app launched by a desktop
//! session or a wrapper such as Nix can inherit a shell that is not the
//! account's login shell. The password database remains the source of truth
//! there, while Windows keeps its `COMSPEC` convention.

use std::ffi::{OsStr, OsString};

/// The shell configured for this account in the password database.
#[cfg(unix)]
pub(crate) fn account_login_shell() -> Option<OsString> {
    use nix::unistd::{Uid, User};

    User::from_uid(Uid::current())
        .ok()
        .flatten()
        .map(|user| user.shell.into_os_string())
}

#[cfg(not(unix))]
pub(crate) fn account_login_shell() -> Option<OsString> {
    None
}

/// Pick the local shell from the account and the inherited environment.
///
/// The account's configured shell wins on Unix so a launcher's `SHELL` cannot
/// replace a login shell chosen with `chsh`. That shell can be bash or fish, so
/// no name is special-cased. Windows keeps its own `COMSPEC` fallback.
#[cfg(not(windows))]
pub(crate) fn local_shell(inherited: Option<&OsStr>, account: Option<&OsStr>) -> OsString {
    account
        .filter(|shell| !shell.is_empty())
        .or_else(|| inherited.filter(|shell| !shell.is_empty()))
        .unwrap_or_else(|| OsStr::new("/bin/sh"))
        .to_owned()
}

#[cfg(windows)]
pub(crate) fn local_shell(inherited: Option<&OsStr>, _account: Option<&OsStr>) -> OsString {
    inherited
        .filter(|shell| !shell.is_empty())
        .map(OsStr::to_owned)
        .or_else(|| std::env::var_os("COMSPEC"))
        .unwrap_or_else(|| "cmd.exe".into())
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn account_shell_wins_over_an_inherited_launcher_shell() {
        assert_eq!(
            local_shell(Some(OsStr::new("/bin/bash")), Some(OsStr::new("/bin/sh"))),
            OsString::from("/bin/sh")
        );
    }

    #[test]
    fn inherited_shell_is_used_when_the_account_has_none() {
        assert_eq!(
            local_shell(Some(OsStr::new("/bin/bash")), None),
            OsString::from("/bin/bash")
        );
    }

    #[test]
    fn empty_values_do_not_win() {
        assert_eq!(
            local_shell(Some(OsStr::new("/bin/bash")), Some(OsStr::new(""))),
            OsString::from("/bin/bash")
        );
        assert_eq!(
            local_shell(Some(OsStr::new("")), None),
            OsString::from("/bin/sh")
        );
    }
}
