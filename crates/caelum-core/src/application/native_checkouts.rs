//! Identity of native checkouts that never belong to a Boat account.
//!
//! Personal checkouts use `ssh-<uuid>` IDs and `ssh://checkout/<id>` project
//! keys. They share the native session engine with Boat checkouts but must not
//! reach Boat lifecycle, managed-chat, stats or account operations.

use crate::remote::Checkout;

pub(crate) fn is_personal_checkout(id: &str, checkout: &Checkout) -> bool {
    checkout.ssh_machine_id().is_some()
        || id.starts_with("ssh-")
        || checkout.source.project.starts_with("ssh://checkout/")
}
