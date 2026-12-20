use lepton_auth::routes::parse_referer_from_search;
use lepton_auth_ui::{AuthDialog, AuthDialogCallbacks, AuthDialogKind};
use lepton_shell::{
    retain_frozen_post_auth_referer, sanitize_post_auth_navigate_path, signin_landing,
};
use leptos::prelude::*;
use leptos_router::hooks::{use_location, use_navigate};
use uf_product::use_auth_context;

use crate::pages::AuthPageShell;

/// Shared wrapper for `/auth/signin`, `/auth/signup`, and `/auth/logout` routes.
///
/// Freezes the first specific `referer` query value (see
/// [`lepton_shell::retain_frozen_post_auth_referer`]) and calls `trigger_refresh` on
/// success so gated `/user/*` routes pick up the authenticated session. After sign-in,
/// the dialog's `on_redirect` sends you to the frozen referer when the server's landing is
/// its default page ([`lepton_shell::signin_landing`]), and attaches it to confirm-account.
#[component]
pub fn AuthRouteHost(initial_kind: AuthDialogKind, test_id: &'static str) -> impl IntoView {
    let navigate = use_navigate();
    let location = use_location();
    let auth = use_auth_context();
    let referer_path = RwSignal::new(sanitize_post_auth_navigate_path(parse_referer_from_search(
        &location.search.get_untracked(),
    )));
    Effect::new(move |_| {
        let incoming =
            sanitize_post_auth_navigate_path(parse_referer_from_search(&location.search.get()));
        referer_path.update(|frozen| {
            *frozen = retain_frozen_post_auth_referer(frozen, &incoming);
        });
    });
    let referer = Signal::derive(move || referer_path.get());

    let auth_dialog_open = RwSignal::new(true);
    let auth_dialog_kind = RwSignal::new(initial_kind);
    // After sign-in the form hands `redirect_to` to `on_redirect` (`land_after_signin`),
    // which picks the destination; the close effect below must not race it, so it only
    // navigates when the dialog closes without success.
    let auth_finished = RwSignal::new(false);
    let navigate_after_signin = navigate.clone();

    Effect::new(move |was_open: Option<bool>| {
        let open = auth_dialog_open.get();
        if was_open == Some(true) && !open && !auth_finished.get() {
            let target = referer.get();
            navigate(&target, Default::default());
        }
        open
    });

    let close_auth_dialog = Callback::new(move |_| {
        auth_dialog_open.set(false);
    });
    let finish_auth_dialog = {
        let auth = auth.clone();
        Callback::new(move |_| {
            auth.trigger_refresh();
            auth_finished.set(true);
            auth_dialog_open.set(false);
        })
    };

    let land_after_signin = Callback::new(move |redirect_to: String| {
        let target = signin_landing(&referer_path.get_untracked(), &redirect_to, false);
        navigate_after_signin(
            &target,
            leptos_router::NavigateOptions {
                replace: true,
                ..Default::default()
            },
        );
    });

    let switch_to_signin = Callback::new(move |_| {
        auth_dialog_kind.set(AuthDialogKind::Signin);
    });
    let switch_to_signup = Callback::new(move |_| {
        auth_dialog_kind.set(AuthDialogKind::Signup);
    });

    view! {
        <AuthPageShell chrome_interactive=false>
            <div data-testid=test_id>
                <AuthDialog
                    open=auth_dialog_open.into()
                    kind=auth_dialog_kind.into()
                    referer=referer
                    callbacks=AuthDialogCallbacks {
                        on_close: Some(close_auth_dialog),
                        on_success: Some(finish_auth_dialog),
                        on_redirect: Some(land_after_signin),
                        on_switch_signin: Some(switch_to_signin),
                        on_switch_signup: Some(switch_to_signup),
                    }
                />
            </div>
        </AuthPageShell>
    }
}
