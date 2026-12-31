//! Devices on a service user's page: the devices and apps signed in as it, each with its own
//! token, with Rename, Move and Sign out.
//!
//! Devices come from Lepton's device sign-in ([`lepton_auth::device_signin`]). Only the
//! owner who signed a device in may rename or move it; Move asks for the authenticator code
//! and gives the device a new token for the service user it now acts as the next time it
//! calls in. Sign out revokes its token and removes it.
//!
//! The card loads on its own, so the rest of the page never waits for it, and the dialogs
//! sit outside its loading boundary: opening one never reloads the list.

use leptos::prelude::*;
use leptos::task::spawn_local_scoped;
use serde::{Deserialize, Serialize};
use uf_product::components::{Body1, Body1Strong, Caption1, Caption2, Subtitle2};
use uf_product::primitives::*;

use super::step_up::spawn_with_fresh_code_as;

/// One signed-in device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceView {
    /// Device id, for Rename, Move and Sign out.
    pub id: String,
    /// The owner's name for it, for example "ci runner 3".
    pub name: String,
    /// The app and platform it reported: "uf CLI 0.4 · Linux".
    pub client: String,
    /// Service user id it acts as.
    pub service_user_id: String,
    /// That service user's handle, without the `@`, when the viewer can read it.
    pub handle: String,
    /// Day it signed in, for example "Nov 12, 2026".
    pub signed_in_on: String,
    /// When it last called in: "Just now", "Today, 03:00", "Yesterday" or a day.
    pub last_seen: Option<String>,
    /// Day its sign-in ends.
    pub signed_in_until: Option<String>,
    /// Where it asked from.
    pub asked_from: Option<String>,
}

/// Why a service user can't take a device or a token now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActsAsBlock {
    /// It's paused.
    Paused,
    /// It holds as many tokens as it may.
    Full,
}

/// A service user the viewer owns, as an "Acts as" choice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActsAsChoice {
    /// Service user id.
    pub id: String,
    /// Handle, without the `@`.
    pub handle: String,
    /// Display name.
    pub display_name: String,
    /// Its groups, joined: "Metrics readers", or "No groups yet".
    pub holds: String,
    /// Token slots in use, devices included.
    pub used: usize,
    /// Most tokens it may hold.
    pub limit: usize,
    /// Why it can't be picked now, if it can't.
    pub blocked: Option<ActsAsBlock>,
}

impl ActsAsChoice {
    /// Radio text: "@ci-deploy · CI deploy (Metrics readers, 2 of 5 tokens)", or "(can't use
    /// now)" when it's switched off.
    #[must_use]
    pub fn radio_label(&self) -> String {
        if self.blocked.is_some() {
            format!("@{} · {} (can't use now)", self.handle, self.display_name)
        } else {
            format!(
                "@{} · {} ({}, {} of {} tokens)",
                self.handle, self.display_name, self.holds, self.used, self.limit
            )
        }
    }
}

/// Why each switched-off choice is off, as one hint: "@home-dashboard: it has 5 of 5 tokens;
/// sign out a device or revoke a token first. @release-notes: it's paused; resume it first."
#[must_use]
pub fn blocked_reasons(choices: &[ActsAsChoice]) -> Option<String> {
    let parts: Vec<String> = choices
        .iter()
        .filter_map(|c| {
            c.blocked.map(|b| match b {
                ActsAsBlock::Full => format!(
                    "@{}: it has {} of {} tokens; sign out a device or revoke a token first",
                    c.handle, c.used, c.limit
                ),
                ActsAsBlock::Paused => format!("@{}: it's paused; resume it first", c.handle),
            })
        })
        .collect();
    (!parts.is_empty()).then(|| format!("{}.", parts.join(". ")))
}

/// "uf CLI 0.4 · Linux": the client, and the platform from the user agent's first
/// parenthesis when it has one.
#[cfg(any(feature = "ssr", test))]
#[must_use]
pub fn client_line(client: &str, user_agent: Option<&str>) -> String {
    let platform = user_agent
        .and_then(|ua| ua.split_once('(').map(|(_, rest)| rest))
        .and_then(|rest| rest.split([')', ';']).next())
        .map(str::trim)
        .filter(|p| !p.is_empty());
    match platform {
        Some(p) => format!("{client} · {p}"),
        None => client.to_string(),
    }
}

/// "Just now", "Today, 07:12", "Yesterday", or the day.
#[cfg(feature = "ssr")]
pub fn last_seen_text(
    at: &chrono::DateTime<chrono::Utc>,
    now: chrono::DateTime<chrono::Utc>,
) -> String {
    let ago = now.signed_duration_since(*at);
    if ago < chrono::Duration::minutes(2) {
        "Just now".to_string()
    } else if at.date_naive() == now.date_naive() {
        format!("Today, {}", at.format("%H:%M"))
    } else if Some(at.date_naive()) == now.date_naive().pred_opt() {
        "Yesterday".to_string()
    } else {
        crate::tokens::display_day(at)
    }
}

#[cfg(feature = "ssr")]
pub mod ssr {
    use std::collections::HashMap;

    use lepton_auth::device_signin::{DeviceListing, DeviceSigninError};
    use lepton_identity::generated::SignedInDeviceStatus;
    use lepton_identity::generated::{ServiceUserAccount, ServiceUserAccountStatus};
    use lepton_identity::service_users::ServiceUserId;
    use leptos::prelude::ServerFnError;
    use valence::Valence;

    use super::{client_line, last_seen_text, ActsAsBlock, ActsAsChoice, DeviceView};
    use crate::tokens::display_day;
    use crate::tokens::ssr::row_id;

    pub fn device_err(op: &'static str, e: &DeviceSigninError) -> ServerFnError {
        if matches!(e, DeviceSigninError::Store) {
            tracing::warn!(target: "lepton_app.devices", op, reason_class = e.reason_class(), "device server fn failed");
        }
        ServerFnError::new(e.to_string())
    }

    /// A device row, with the handle from `handles` (service user id to handle).
    pub fn view(listing: &DeviceListing, handles: &HashMap<String, String>) -> DeviceView {
        let d = &listing.device;
        let service_user_id = d
            .service_user()
            .map(|rid| rid.id().to_string())
            .unwrap_or_default();
        let now = chrono::Utc::now();
        DeviceView {
            id: row_id(d.id()),
            name: d.name().clone(),
            client: client_line(d.client(), d.user_agent().map(String::as_str)),
            handle: handles.get(&service_user_id).cloned().unwrap_or_default(),
            service_user_id,
            signed_in_on: display_day(d.signed_in_at()),
            last_seen: listing
                .last_seen_at
                .as_ref()
                .map(|at| last_seen_text(at, now)),
            signed_in_until: d.signed_in_until().map(display_day),
            asked_from: d.asked_from().cloned(),
        }
    }

    pub fn su_id(s: &ServiceUserAccount) -> String {
        row_id(s.id())
    }

    /// The viewer's own service users as "Acts as" choices, minus `except`.
    pub async fn owned_choices(
        v: &Valence,
        except: Option<&str>,
    ) -> Result<Vec<ActsAsChoice>, ServerFnError> {
        let mine = lepton_auth::service_users::list_my_service_users(v)
            .await
            .map_err(|e| crate::service_users::server::ssr::service_user_err("choices", &e))?;
        let backend = crate::service_users::port::use_service_user_access_backend();
        let limit = lepton_auth::service_users::MAX_TOKENS_PER_SERVICE_USER;
        let now = chrono::Utc::now();
        let mut out = Vec::new();
        for s in &mine {
            let id_text = su_id(s);
            if except == Some(id_text.as_str()) {
                continue;
            }
            let Ok(id) = ServiceUserId::parse(&id_text) else {
                continue;
            };
            let live = lepton_auth::service_users::list_service_user_tokens(v, &id)
                .await
                .map(|rows| {
                    rows.iter()
                        .filter(|r| r.revoked_at().is_none() && *r.expires_at() > now)
                        .count()
                })
                .unwrap_or(0);
            let pending = lepton_auth::device_signin::list_service_user_devices(v, &id)
                .await
                .map(|list| {
                    list.iter()
                        .filter(|d| matches!(d.device.status(), SignedInDeviceStatus::IssuePending))
                        .count()
                })
                .unwrap_or(0);
            let used = live + pending;
            let holds = match &backend {
                Some(b) => {
                    let groups = b.service_user_groups(v, &id).await.unwrap_or_default();
                    if groups.is_empty() {
                        "No groups yet".to_string()
                    } else {
                        groups
                            .iter()
                            .map(|g| g.name.clone())
                            .collect::<Vec<_>>()
                            .join(", ")
                    }
                }
                None => "No groups yet".to_string(),
            };
            let blocked = if matches!(s.status(), ServiceUserAccountStatus::Suspended) {
                Some(ActsAsBlock::Paused)
            } else if used >= limit {
                Some(ActsAsBlock::Full)
            } else {
                None
            };
            out.push(ActsAsChoice {
                id: id_text,
                handle: s.handle().clone(),
                display_name: s.display_name().clone(),
                holds,
                used,
                limit,
                blocked,
            });
        }
        out.sort_by(|a, b| a.handle.cmp(&b.handle));
        Ok(out)
    }
}

/// Devices signed in as one service user, newest first.
#[uf_product_macros::server]
pub async fn list_service_user_devices(
    /// Service user id.
    service_user_id: String,
) -> Result<Vec<DeviceView>, ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        use super::server::ssr as su;

        let (v, _) = su::session().await?;
        let id = su::parse_id(&service_user_id)?;
        let service_user = lepton_auth::service_users::get_service_user(&v, &id)
            .await
            .map_err(|e| su::service_user_err("devices", &e))?;
        let handles =
            std::iter::once((ssr::su_id(&service_user), service_user.handle().clone())).collect();
        let mut list = lepton_auth::device_signin::list_service_user_devices(&v, &id)
            .await
            .map_err(|e| ssr::device_err("devices", &e))?;
        list.sort_by(|a, b| b.device.signed_in_at().cmp(a.device.signed_in_at()));
        Ok(list.iter().map(|d| ssr::view(d, &handles)).collect())
    }
    #[cfg(not(feature = "ssr"))]
    {
        let _ = service_user_id;
        Err(ServerFnError::new("server only"))
    }
}

/// Rename a device. The name is the owner's own label; the app and platform stay as the
/// device reported them.
#[uf_product_macros::server]
pub async fn rename_device(
    /// Device id.
    device_id: String,
    /// New name, 1 to 80 characters.
    name: String,
) -> Result<(), ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        let (v, _) = super::server::ssr::session().await?;
        lepton_auth::device_signin::rename_device(&v, &device_id, name.trim())
            .await
            .map_err(|e| ssr::device_err("rename", &e))?;
        tracing::info!(target: "lepton_app.devices", "device renamed");
        Ok(())
    }
    #[cfg(not(feature = "ssr"))]
    {
        let _ = (device_id, name);
        Err(ServerFnError::new("server only"))
    }
}

/// The service users a device may move to: the viewer's own, minus the one it acts as now.
#[uf_product_macros::server]
pub async fn move_choices(
    /// Service user the device acts as now.
    current_service_user_id: String,
) -> Result<Vec<ActsAsChoice>, ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        let (v, _) = super::server::ssr::session().await?;
        ssr::owned_choices(&v, Some(&current_service_user_id)).await
    }
    #[cfg(not(feature = "ssr"))]
    {
        let _ = current_service_user_id;
        Err(ServerFnError::new("server only"))
    }
}

/// Move a device to another service user the viewer owns. Needs a fresh authenticator code. The device stays signed in; its old token stops working now and it gets a
/// new one the next time it calls in.
#[uf_product_macros::server(step_up = "fresh")]
pub async fn move_device(
    /// Device id.
    device_id: String,
    /// Service user it acts as from now on.
    to_service_user_id: String,
    /// Fresh authenticator code confirming the move.
    totp_code: String,
) -> Result<(), ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        use super::server::ssr as su;

        crate::tokens::ssr::confirm_code(&totp_code).await?;
        let (v, _) = su::session().await?;
        let to = su::parse_id(&to_service_user_id)?;
        lepton_auth::device_signin::move_device(&v, &device_id, &to)
            .await
            .map_err(|e| ssr::device_err("move", &e))?;
        tracing::info!(target: "lepton_app.devices", to_service_user_id = to.as_str(), "device moved");
        Ok(())
    }
    #[cfg(not(feature = "ssr"))]
    {
        let _ = (device_id, to_service_user_id, totp_code);
        Err(ServerFnError::new("server only"))
    }
}

/// Sign a device out: its token stops working now and the device is removed.
#[uf_product_macros::server]
pub async fn sign_out_device(
    /// Device id.
    device_id: String,
) -> Result<(), ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        let (v, _) = super::server::ssr::session().await?;
        lepton_auth::device_signin::sign_out_device(&v, &device_id)
            .await
            .map_err(|e| ssr::device_err("sign_out", &e))?;
        tracing::info!(target: "lepton_app.devices", "device signed out");
        Ok(())
    }
    #[cfg(not(feature = "ssr"))]
    {
        let _ = device_id;
        Err(ServerFnError::new("server only"))
    }
}

/// The `reason_class=` value in a server error, or `""`.
fn reason_class(raw: &str) -> &str {
    raw.split("reason_class=")
        .nth(1)
        .and_then(|rest| rest.split([':', ' ']).next())
        .unwrap_or("")
}

/// Explain a device server error without showing server text.
#[must_use]
pub fn device_error(raw: &str) -> &'static str {
    if raw.contains("totp_enrollment_required") {
        return "Set up an authenticator in Account Settings before this action.";
    }
    if raw.contains("STEP_UP:") {
        return "Confirm it's you with your authenticator code, then try again.";
    }
    match reason_class(raw) {
        "session" | "actor" => "Sign in again to manage devices.",
        "step_up" => "Confirm it's you with your authenticator code, then try again.",
        "paused" => "That service user is paused. Resume it first.",
        "quota" => {
            "That service user has all the tokens it may hold. Sign out a device or revoke a token first."
        }
        "forbidden" => "Only the person who owns this service user can do that.",
        "not_found" => "That device is already gone. Reload to see the current list.",
        "profile" => "Give the device a name of up to 80 characters.",
        "not_configured" => "Device sign-in isn't available on this site yet.",
        _ => "Something went wrong. Nothing was changed. Try again.",
    }
}

/// What a device row's buttons open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceAction {
    Rename(DeviceView),
    Move(DeviceView),
    SignOut(DeviceView),
}

/// "Acts as": one radio per choice, switched-off ones disabled, and the reasons under them.
#[component]
pub fn ActsAsRadios(
    /// Choices to list.
    choices: Vec<ActsAsChoice>,
    /// Picked service user id.
    picked: RwSignal<Option<String>>,
    /// Test id prefix for each radio: `{test_prefix}-{handle}`.
    test_prefix: &'static str,
    /// Extra radios after the choices, such as "New service user for this device".
    #[prop(optional)]
    children: Option<Children>,
) -> impl IntoView {
    let reasons = blocked_reasons(&choices);
    view! {
        <Field label="Acts as">
            <Flex vertical=true gap=FlexGap::Small>
                <RadioGroup bind=RadioGroupBind::from(picked)>
                    // Built here so each Radio sits under its RadioGroup.
                    {choices
                        .iter()
                        .map(|c| {
                            let test_id = format!("{test_prefix}-{}", c.handle);
                            let label = c.radio_label();
                            if c.blocked.is_some() {
                                // Orbital's Radio has no disabled prop; a disabled fieldset turns this one off.
                                view! {
                                    <fieldset disabled=true aria-disabled="true" data-testid=test_id style="border: 0; margin: 0; padding: 0; min-width: 0;">
                                        <Radio value=c.id.clone() label=label />
                                    </fieldset>
                                }
                                .into_any()
                            } else {
                                view! { <div data-testid=test_id><Radio value=c.id.clone() label=label /></div> }.into_any()
                            }
                        })
                        .collect_view()}
                    {children.map(|c| c())}
                </RadioGroup>
                {reasons.map(|r| view! {
                    <div data-testid=format!("{test_prefix}-reasons")><Caption2>{r}</Caption2></div>
                })}
            </Flex>
        </Field>
    }
}

/// A dialog's open flag that follows `action`, and clears it when the dialog closes itself
/// (Escape or a click outside).
fn open_for(
    action: RwSignal<Option<DeviceAction>>,
    is_mine: fn(&DeviceAction) -> bool,
) -> RwSignal<bool> {
    let open = RwSignal::new(false);
    Effect::new(move |_| {
        let want = action.with(|a| a.as_ref().is_some_and(is_mine));
        if open.get_untracked() != want {
            open.set(want);
        }
    });
    Effect::new(move |_| {
        if !open.get() && action.with_untracked(|a| a.as_ref().is_some_and(is_mine)) {
            action.set(None);
        }
    });
    open
}

fn move_request(name: &str) -> lepton_auth_ui::StepUpRequest {
    lepton_auth_ui::StepUpRequest {
        title: "Confirm it's you".to_string(),
        description: Some(format!(
            "Enter the code from your authenticator app to move {name}."
        )),
        action: None,
        policy: lepton_auth_ui::StepUpPolicy::Totp,
    }
}

/// Rename, Move and Sign out dialogs for one device at a time. `action` says which is open;
/// `on_done` runs after a change so the lists reload.
#[component]
pub fn DeviceDialogs(
    action: RwSignal<Option<DeviceAction>>,
    on_done: Callback<()>,
    /// Test id prefix: `{prefix}-rename`, `{prefix}-move`, `{prefix}-sign-out`.
    prefix: &'static str,
) -> impl IntoView {
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let name = RwSignal::new(String::new());
    let picked = RwSignal::new(None::<String>);
    let current = Memo::new(move |_| {
        action.with(|a| match a {
            Some(DeviceAction::Rename(d) | DeviceAction::Move(d) | DeviceAction::SignOut(d)) => {
                Some(d.clone())
            }
            None => None,
        })
    });
    Effect::new(move |_| {
        if let Some(Some(DeviceAction::Rename(d))) = action.with(|a| Some(a.clone())) {
            name.set(d.name);
        }
        error.set(None);
        picked.set(None);
    });
    let rename_open = open_for(action, |a| matches!(a, DeviceAction::Rename(_)));
    let move_open = open_for(action, |a| matches!(a, DeviceAction::Move(_)));
    let sign_out_open = open_for(action, |a| matches!(a, DeviceAction::SignOut(_)));
    // Keyed only on the device being moved, so opening Move loads its choices and nothing else.
    let move_from = Memo::new(move |_| {
        action.with(|a| match a {
            Some(DeviceAction::Move(d)) => Some(d.service_user_id.clone()),
            _ => None,
        })
    });
    let choices = Resource::new(
        move || move_from.get(),
        |from| async move {
            match from {
                Some(from) => move_choices(from).await.map(Some),
                None => Ok(None),
            }
        },
    );
    let close = move |_| action.set(None);
    let finish = move || {
        busy.set(false);
        action.set(None);
        on_done.run(());
    };

    let save = move |_| {
        let Some(d) = current.get_untracked() else {
            return;
        };
        busy.set(true);
        error.set(None);
        let n = name.get_untracked();
        spawn_local_scoped(async move {
            match rename_device(d.id, n).await {
                Ok(()) => finish(),
                Err(e) => {
                    busy.set(false);
                    error.set(Some(e.to_string()));
                }
            }
        });
    };
    let do_move = move |_| {
        let Some(d) = current.get_untracked() else {
            return;
        };
        let Some(to) = picked.get_untracked() else {
            return;
        };
        error.set(None);
        let device_id = d.id.clone();
        spawn_with_fresh_code_as(
            move_request(&d.name),
            error,
            Callback::new(move |()| finish()),
            move |code| {
                let (device_id, to) = (device_id.clone(), to.clone());
                async move { move_device(device_id, to, code).await }
            },
        );
    };
    let sign_out = move |_| {
        let Some(d) = current.get_untracked() else {
            return;
        };
        busy.set(true);
        error.set(None);
        spawn_local_scoped(async move {
            match sign_out_device(d.id).await {
                Ok(()) => finish(),
                Err(e) => {
                    busy.set(false);
                    error.set(Some(e.to_string()));
                }
            }
        });
    };
    let error_bar = move || {
        error.get().map(|e| {
            view! {
                <div data-testid=format!("{prefix}-dialog-error")>
                    <MessageBar intent=MessageBarIntent::Error>{device_error(&e)}</MessageBar>
                </div>
            }
        })
    };
    let device_name = move || current.get().map(|d| d.name).unwrap_or_default();

    view! {
        <Dialog open=rename_open>
            <DialogSurface>
                <DialogBody>
                    <DialogTitle>{move || format!("Rename {}", device_name())}</DialogTitle>
                    <DialogContent>
                        <div data-testid=format!("{prefix}-rename")>
                            <Flex vertical=true gap=FlexGap::Medium>
                                <div data-testid=format!("{prefix}-rename-name")>
                                    <Field label="Name" required=true>
                                        <Input bind=InputBind { name: "name".into(), ..InputBind::new(name) } />
                                    </Field>
                                </div>
                                {error_bar}
                            </Flex>
                        </div>
                    </DialogContent>
                    <DialogActions>
                        <Button appearance=ButtonAppearance::Secondary on_click=Callback::new(close)>"Cancel"</Button>
                        <div data-testid=format!("{prefix}-rename-save")>
                            <Button
                                appearance=ButtonAppearance::Primary
                                disabled=Signal::derive(move || busy.get() || name.with(|n| n.trim().is_empty()))
                                on_click=Callback::new(save)
                            >
                                "Save"
                            </Button>
                        </div>
                    </DialogActions>
                </DialogBody>
            </DialogSurface>
        </Dialog>
        <Dialog open=move_open>
            <DialogSurface>
                <DialogBody>
                    <DialogTitle>{move || format!("Move {}", device_name())}</DialogTitle>
                    <DialogContent>
                        <div data-testid=format!("{prefix}-move")>
                            <Flex vertical=true gap=FlexGap::Medium>
                                <Body1>{move || current.get().map(|d| format!("{} acts as @{} today. Pick who it acts as from now on.", d.name, d.handle)).unwrap_or_default()}</Body1>
                                <Suspense fallback=|| view! { <Skeleton><SkeletonItem /></Skeleton> }>
                                    {move || choices.get().map(|res| match res {
                                        Ok(Some(list)) if list.is_empty() => view! {
                                            <div data-testid=format!("{prefix}-move-none")>
                                                <Caption1>"You have no other service user to move it to. Create one under Service users first."</Caption1>
                                            </div>
                                        }.into_any(),
                                        Ok(Some(list)) => view! {
                                            <ActsAsRadios choices=list picked=picked test_prefix="device-move-pick" />
                                        }.into_any(),
                                        Ok(None) => ().into_any(),
                                        Err(e) => view! {
                                            <MessageBar intent=MessageBarIntent::Error>{device_error(&e.to_string())}</MessageBar>
                                        }.into_any(),
                                    })}
                                </Suspense>
                                <Caption1>"The device stays signed in. Its old token stops working, and it gets a new one for the service user you pick the next time it calls in. You'll confirm with your authenticator code."</Caption1>
                                {error_bar}
                            </Flex>
                        </div>
                    </DialogContent>
                    <DialogActions>
                        <Button appearance=ButtonAppearance::Secondary on_click=Callback::new(close)>"Cancel"</Button>
                        <div data-testid=format!("{prefix}-move-submit")>
                            <Button
                                appearance=ButtonAppearance::Primary
                                disabled=Signal::derive(move || busy.get() || picked.with(Option::is_none))
                                on_click=Callback::new(do_move)
                            >
                                "Move"
                            </Button>
                        </div>
                    </DialogActions>
                </DialogBody>
            </DialogSurface>
        </Dialog>
        <Dialog open=sign_out_open>
            <DialogSurface>
                <DialogBody>
                    <DialogTitle>{move || format!("Sign out {}?", device_name())}</DialogTitle>
                    <DialogContent>
                        <div data-testid=format!("{prefix}-sign-out")>
                            <Flex vertical=true gap=FlexGap::Medium>
                                <Body1>"Its token stops working straight away. To use it again, sign it in again from the device."</Body1>
                                {error_bar}
                            </Flex>
                        </div>
                    </DialogContent>
                    <DialogActions>
                        <div data-testid=format!("{prefix}-sign-out-cancel")>
                            <Button appearance=ButtonAppearance::Secondary on_click=Callback::new(close)>"Cancel"</Button>
                        </div>
                        <div data-testid=format!("{prefix}-sign-out-submit")>
                            <Button
                                appearance=ButtonAppearance::Primary
                                disabled=Signal::derive(move || busy.get())
                                on_click=Callback::new(sign_out)
                            >
                                "Sign out"
                            </Button>
                        </div>
                    </DialogActions>
                </DialogBody>
            </DialogSurface>
        </Dialog>
    }
}

/// The Devices card on a service user's page.
#[component]
pub fn DevicesCard(
    service_user_id: String,
    handle: String,
    /// Runs after a change, so the Tokens card reloads too.
    on_changed: Callback<()>,
) -> impl IntoView {
    let id = service_user_id.clone();
    let devices = Resource::new(move || id.clone(), list_service_user_devices);
    let action = RwSignal::new(None::<DeviceAction>);
    let caption = format!("Devices and apps that act as @{handle}. Each one has its own token.");
    let empty_handle = handle.clone();
    view! {
        <div data-testid="service-user-detail-devices" id="devices">
            <Card>
                <CardHeader>
                    <Subtitle2>
                        <Transition fallback=|| "Devices">
                            {move || devices.get().map(|res| match res {
                                Ok(list) => format!("Devices ({})", list.len()),
                                Err(_) => "Devices".to_string(),
                            })}
                        </Transition>
                    </Subtitle2>
                    <CardHeaderDescription slot>
                        <Caption2>{caption}</Caption2>
                    </CardHeaderDescription>
                </CardHeader>
                <CardContent>
                    <Transition fallback=|| view! {
                        <div data-testid="service-user-detail-devices-loading">
                            <Skeleton><SkeletonItem /><SkeletonItem /></Skeleton>
                        </div>
                    }>
                        {move || devices.get().map(|res| match res {
                            Ok(list) if list.is_empty() => {
                                let empty_handle = empty_handle.clone();
                                view! {
                                <div data-testid="service-user-detail-devices-empty">
                                    <Caption2>
                                        {format!("No devices are signed in as @{empty_handle}. Run ")}
                                        <code>"uf login --device"</code>
                                        {format!(" on a device, or sign in from a FamBam app, and pick @{empty_handle}.")}
                                    </Caption2>
                                </div>
                                }.into_any()
                            }
                            Ok(list) => view! {
                                <Flex vertical=true gap=FlexGap::Medium>
                                    {list.into_iter().map(|d| view! { <DeviceRow device=d action=action /> }).collect_view()}
                                </Flex>
                            }.into_any(),
                            Err(_) => view! {
                                <div data-testid="service-user-detail-devices-error">
                                    <MessageBar intent=MessageBarIntent::Error>
                                        <MessageBarBody>"Couldn't load its devices. Try again."</MessageBarBody>
                                        <MessageBarActions>
                                            <div data-testid="service-user-detail-devices-retry">
                                                <Button on_click=Callback::new(move |_| devices.refetch())>"Try again"</Button>
                                            </div>
                                        </MessageBarActions>
                                    </MessageBar>
                                </div>
                            }.into_any(),
                        })}
                    </Transition>
                </CardContent>
            </Card>
            <DeviceDialogs
                action=action
                on_done=Callback::new(move |()| {
                    devices.refetch();
                    on_changed.run(());
                })
                prefix="device-dialog"
            />
        </div>
    }
}

#[component]
fn DeviceRow(device: DeviceView, action: RwSignal<Option<DeviceAction>>) -> impl IntoView {
    let mut parts = vec![format!("Signed in {}", device.signed_in_on)];
    if let Some(at) = &device.last_seen {
        parts.push(format!("Last seen {at}"));
    }
    if let Some(from) = &device.asked_from {
        parts.push(from.clone());
    }
    let seen = parts.join(" · ");
    let until = device
        .signed_in_until
        .as_ref()
        .map(|d| format!("Stays signed in until {d}"));
    let test_id = format!("device-row-{}", device.name);
    let (d1, d2, d3) = (device.clone(), device.clone(), device.clone());
    view! {
        <div data-testid=test_id class="device-row" data-device-id=device.id.clone()>
            <Flex justify=FlexJustify::SpaceBetween align=FlexAlign::Center gap=FlexGap::Small wrap=FlexWrap::Wrap>
                <Flex vertical=true>
                    <Flex gap=FlexGap::Small align=FlexAlign::Center wrap=FlexWrap::Wrap>
                        <Body1Strong>{device.name.clone()}</Body1Strong>
                        <Caption1>{device.client.clone()}</Caption1>
                    </Flex>
                    <Caption2>{seen}</Caption2>
                    {until.map(|u| view! { <Caption2>{u}</Caption2> })}
                </Flex>
                <Flex gap=FlexGap::Small wrap=FlexWrap::Wrap>
                    <div data-testid="device-rename">
                        <Button on_click=Callback::new(move |_| action.set(Some(DeviceAction::Rename(d1.clone()))))>"Rename"</Button>
                    </div>
                    <div data-testid="device-move">
                        <Button on_click=Callback::new(move |_| action.set(Some(DeviceAction::Move(d2.clone()))))>"Move"</Button>
                    </div>
                    <div data-testid="device-sign-out">
                        <Button appearance=ButtonAppearance::Subtle on_click=Callback::new(move |_| action.set(Some(DeviceAction::SignOut(d3.clone()))))>"Sign out"</Button>
                    </div>
                </Flex>
            </Flex>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(handle: &str, used: usize, blocked: Option<ActsAsBlock>) -> ActsAsChoice {
        ActsAsChoice {
            id: format!("id-{handle}"),
            handle: handle.into(),
            display_name: "Name".into(),
            holds: "No groups yet".into(),
            used,
            limit: 5,
            blocked,
        }
    }

    #[test]
    fn radio_label_reads_like_the_mock() {
        assert_eq!(
            choice("ci-deploy", 2, None).radio_label(),
            "@ci-deploy · Name (No groups yet, 2 of 5 tokens)"
        );
        assert_eq!(
            choice("release-notes", 0, Some(ActsAsBlock::Paused)).radio_label(),
            "@release-notes · Name (can't use now)"
        );
    }

    #[test]
    fn blocked_reasons_join_into_one_hint() {
        assert_eq!(blocked_reasons(&[choice("a", 1, None)]), None);
        let hint = blocked_reasons(&[
            choice("home-dashboard", 5, Some(ActsAsBlock::Full)),
            choice("release-notes", 0, Some(ActsAsBlock::Paused)),
        ]);
        assert_eq!(
            hint.as_deref(),
            Some(
            "@home-dashboard: it has 5 of 5 tokens; sign out a device or revoke a token first. @release-notes: it's paused; resume it first.")
        );
    }

    #[cfg(feature = "ssr")]
    #[test]
    fn acts_as_radios_render_inside_their_group() {
        let html = Owner::new().with(|| {
            let picked = RwSignal::new(None::<String>);
            view! {
                <ActsAsRadios
                    choices=vec![choice("metrics-agent", 1, None), choice("home-dashboard", 10, Some(ActsAsBlock::Full))]
                    picked=picked
                    test_prefix="device-move-pick"
                />
            }
            .to_html()
        });
        assert!(html.contains("device-move-pick-metrics-agent"), "{html}");
        assert!(html.contains("device-move-pick-reasons"));
    }

    #[test]
    fn client_line_adds_the_platform() {
        assert_eq!(
            client_line("uf CLI 0.4", Some("uf/0.4 (Linux)")),
            "uf CLI 0.4 · Linux"
        );
        assert_eq!(
            client_line("FamBam for iOS 0.9", Some("FamBam/0.9 (iPhone; iOS 18)")),
            "FamBam for iOS 0.9 · iPhone"
        );
        assert_eq!(client_line("uf CLI 0.4", None), "uf CLI 0.4");
        assert_eq!(client_line("uf CLI 0.4", Some("curl/8")), "uf CLI 0.4");
    }

    #[test]
    fn device_error_maps_reason_classes() {
        for (raw, expected) in [
            ("reason_class=paused", "paused"),
            ("reason_class=quota: limit 10", "all the tokens"),
            ("reason_class=forbidden", "owns this service user"),
            ("reason_class=not_found", "already gone"),
            ("reason_class=profile: name", "name of up to 80"),
            ("STEP_UP:step_up_required", "authenticator"),
        ] {
            assert!(device_error(raw).contains(expected), "{raw}");
        }
        assert!(device_error("boom").starts_with("Something went wrong"));
    }
}
