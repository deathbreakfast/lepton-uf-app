//! Ask to join Service user creators from wherever a page says you can't create service users.
//!
//! [`ServiceUserCreatorsRequestPort`] plugs Lepton's request into Orbital's shared
//! [`PermissionRequestDialog`](uf_product::PermissionRequestDialog): its `submit` calls
//! [`request_service_user_creators_access`], which hands the request to the host's
//! [`ServiceUserAccessBackend`](super::ServiceUserAccessBackend) on the signed-in person's Valence.

use leptos::prelude::*;
use uf_product::permissions::{PermissionRequestDraft, PermissionRequestPort, PortFuture};

use super::port::SERVICE_USER_CREATORS_GROUP;

/// Ask the owners of Service user creators to add the signed-in person.
///
/// The group is fixed, so this endpoint can't be used to ask for any other group.
#[uf_product_macros::server]
pub async fn request_service_user_creators_access(
    /// Why the person needs to create service users.
    reason: String,
) -> Result<(), ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        use super::server::ssr;

        let (v, _) = ssr::session().await?;
        let backend = ssr::backend()?;
        backend
            .create_permission_request(&v, SERVICE_USER_CREATORS_GROUP, reason.trim(), None)
            .await
            .map_err(|e| ssr::access_err("request_creators", &e))
    }
    #[cfg(not(feature = "ssr"))]
    {
        let _ = reason;
        Err(ServerFnError::new("server only"))
    }
}

/// What the request dialog shows when the request didn't go out. Empty means the dialog's
/// own "The request wasn't sent. Try again." line.
#[must_use]
pub fn creators_request_error(raw: &str) -> String {
    let class = raw
        .split("reason_class=")
        .nth(1)
        .and_then(|rest| rest.split([':', ' ']).next())
        .unwrap_or("");
    match class {
        "already_has_access" => {
            format!("You're already in {SERVICE_USER_CREATORS_GROUP}. Reload the page.")
        }
        "already_requested" => {
            "You already asked. The owners will decide, and you'll get a notification.".to_string()
        }
        "reason" => "Say briefly why you need to create service users.".to_string(),
        "not_configured" => "This site can't take access requests.".to_string(),
        _ => String::new(),
    }
}

/// [`PermissionRequestPort`] that asks to join Service user creators. It offers no service
/// users under "Request for": the request is always for the reader.
#[derive(Clone, Copy, Debug, Default)]
pub struct ServiceUserCreatorsRequestPort;

impl PermissionRequestPort for ServiceUserCreatorsRequestPort {
    fn submit(&self, draft: PermissionRequestDraft) -> PortFuture<()> {
        Box::pin(async move {
            request_service_user_creators_access(draft.reason)
                .await
                .map_err(|e| creators_request_error(&e.to_string()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_errors_read_plainly_and_never_echo_server_text() {
        assert!(
            creators_request_error("error: reason_class=already_has_access").contains("already in")
        );
        assert!(creators_request_error("reason_class=already_requested").contains("already asked"));
        assert!(creators_request_error("reason_class=reason").contains("Say briefly why"));
        assert!(creators_request_error("reason_class=not_configured").contains("can't take"));
        assert_eq!(
            creators_request_error("reason_class=store: db exploded"),
            ""
        );
        assert_eq!(creators_request_error("db exploded"), "");
    }
}
