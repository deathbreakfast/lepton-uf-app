//! `/auth/device`: sign in a device, such as `uf login --device` on a laptop.
//!
//! The device shows a code; the person enters it here, checks the device and the code, picks
//! one of their own service users for it to act as (or makes a new one), ticks the APIs it
//! can call and how long it stays signed in, and allows it after confirming with their
//! authenticator. A device never acts as the person. Lepton does the work
//! ([`lepton_auth::device_signin`]); these server functions only shape it for the page.
//!
//! The device's sign-in link carries the code as `?user_code=`, which fills the form.

use leptos::prelude::*;
use leptos::task::spawn_local_scoped;
use leptos_router::hooks::use_location;
use serde::{Deserialize, Serialize};
use uf_product::components::{
    Body1, Caption1, Caption1Strong, Caption2, ContentContainer, EmptyState,
    EmptyStateCallToAction, RadioGroupLayout, Subtitle2,
};
use uf_product::primitives::*;

use lepton_app::service_users::{ServiceUserCreatorsRequestPort, SERVICE_USER_CREATORS_GROUP};
use uf_product::permissions::{
    PermissionRequestDialog, PermissionRequestTarget, RequestSentNotice,
};

use crate::pages::AuthPageShell;

/// One API a token can call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceScopeOption {
    /// Scope key, for example `magnon:read`.
    pub key: String,
    /// Checkbox label.
    pub label: String,
}

/// One of the viewer's service users the device may act as.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceActsAs {
    /// Service user id.
    pub id: String,
    /// Handle, without the `@`.
    pub handle: String,
    /// Display name.
    pub display_name: String,
    /// Token slots in use.
    pub used: usize,
    /// Most tokens it may hold.
    pub limit: usize,
    /// `"paused"` or `"token_limit"` when it can't take the device now.
    pub unavailable: Option<String>,
}

/// A pending sign-in request, as the confirm step shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceRequestView {
    /// The code, as stored: `WDJB-MJHT`.
    pub user_code: String,
    /// "uf CLI 0.4 on mei-laptop".
    pub device: String,
    /// The device's own name, for the new service user's name.
    pub device_name: String,
    /// "Linux · 203.0.113.24".
    pub asked_from: Option<String>,
    /// The API the device asked for; these start ticked.
    pub requested_scopes: Vec<String>,
    /// Every API the host registered.
    pub scopes: Vec<DeviceScopeOption>,
    /// The viewer's own service users.
    pub choices: Vec<DeviceActsAs>,
    /// Whether the viewer may make a new service user.
    pub can_create: bool,
    /// A free handle built from the device's name, when the viewer may create one.
    pub suggested_handle: String,
    /// When the code stops working, as a Unix time.
    pub expires_at: i64,
}

/// A device just allowed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceApproved {
    /// Service user id it acts as.
    pub service_user_id: String,
    /// Its handle.
    pub handle: String,
}

/// What the person picked on the confirm step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceApproval {
    /// Service user id to act as, or `None` to make a new one.
    pub act_as: Option<String>,
    /// New service user's display name.
    pub new_name: String,
    /// New service user's handle.
    pub new_handle: String,
    /// Scope keys it may call.
    pub scopes: Vec<String>,
    /// 30 or 90.
    pub days: u32,
    /// When the code stops working, as the lookup gave it; a refusal after this reads as
    /// expired rather than used.
    pub expires_at: i64,
}

/// Whether a handle typed for a new service user can be used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceHandleCheck {
    /// Free.
    Free,
    /// Taken; a free one to try instead.
    Taken(Option<String>),
    /// Breaks the handle rules.
    Invalid,
}

#[cfg(feature = "ssr")]
mod ssr {
    use leptos::prelude::ServerFnError;
    use valence::Valence;

    pub async fn session() -> Result<Valence, ServerFnError> {
        let (ctx, _) = lepton_auth::require_auth_user().await?;
        lepton_auth::user_valence(&ctx)
    }

    pub fn err(
        op: &'static str,
        e: &lepton_auth::device_signin::DeviceSigninError,
    ) -> ServerFnError {
        if matches!(e, lepton_auth::device_signin::DeviceSigninError::Store) {
            tracing::warn!(target: "lepton_auth_app.device", op, reason_class = e.reason_class(), "device sign-in server fn failed");
        }
        ServerFnError::new(e.to_string())
    }

    /// "Linux · 203.0.113.24": the platform from the user agent, then the address.
    pub fn asked_from(user_agent: Option<&str>, address: Option<&str>) -> Option<String> {
        let platform = user_agent
            .and_then(|ua| ua.split_once('(').map(|(_, rest)| rest))
            .and_then(|rest| rest.split([')', ';']).next())
            .map(str::trim)
            .filter(|p| !p.is_empty());
        let parts: Vec<&str> = [platform, address].into_iter().flatten().collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }
}

/// Look up a pending sign-in by the code the device shows.
#[uf_product_macros::server]
pub async fn lookup_device_request(
    /// The code as typed; case, spaces and dashes don't matter.
    user_code: String,
) -> Result<DeviceRequestView, ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        let v = ssr::session().await?;
        let request = lepton_auth::device_signin::lookup_device_request(&v, &user_code)
            .await
            .map_err(|e| ssr::err("lookup", &e))?;
        let can_create = match lepton_identity::service_users::installed_service_user_gate() {
            Some(gate) => gate.may_create_service_user(&v).await.unwrap_or(false),
            None => false,
        };
        let suggested_handle = if can_create {
            lepton_auth::service_users::suggest_service_user_handle(&v, &request.device_name)
                .await
                .map(|h| h.as_str().to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        Ok(DeviceRequestView {
            device: format!("{} on {}", request.client, request.device_name),
            device_name: request.device_name.clone(),
            asked_from: ssr::asked_from(
                request.user_agent.as_deref(),
                request.asked_from.as_deref(),
            ),
            requested_scopes: request
                .requested_scopes
                .iter()
                .map(|s| s.as_str().to_string())
                .collect(),
            scopes: lepton_auth::scopes::registered_scopes()
                .iter()
                .map(|info| DeviceScopeOption {
                    key: info.scope.as_str().to_string(),
                    label: info.label.clone(),
                })
                .collect(),
            choices: request
                .choices
                .iter()
                .map(|c| DeviceActsAs {
                    id: c.id.as_str().to_string(),
                    handle: c.handle.clone(),
                    display_name: c.display_name.clone(),
                    used: c.used_token_slots,
                    limit: c.token_limit,
                    unavailable: c.unavailable.map(|u| u.reason_class().to_string()),
                })
                .collect(),
            can_create,
            suggested_handle,
            expires_at: request.expires_at.timestamp(),
            user_code: request.user_code,
        })
    }
    #[cfg(not(feature = "ssr"))]
    {
        let _ = user_code;
        Err(ServerFnError::new("server only"))
    }
}

/// Whether a handle for the device's new service user is free.
#[uf_product_macros::server]
pub async fn check_device_handle(
    /// Handle as typed, without the `@`.
    handle: String,
) -> Result<DeviceHandleCheck, ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        use lepton_auth::service_users::ServiceUserError;
        use lepton_identity::service_users::ServiceUserHandle;

        let v = ssr::session().await?;
        let Ok(parsed) = ServiceUserHandle::parse(handle.trim()) else {
            return Ok(DeviceHandleCheck::Invalid);
        };
        match lepton_auth::service_users::suggest_service_user_handle(&v, parsed.as_str()).await {
            Ok(free) if free.as_str() == parsed.as_str() => Ok(DeviceHandleCheck::Free),
            Ok(free) => Ok(DeviceHandleCheck::Taken(Some(free.as_str().to_string()))),
            Err(ServiceUserError::HandleTaken { suggestion }) => Ok(DeviceHandleCheck::Taken(
                suggestion.map(|s| s.as_str().to_string()),
            )),
            Err(ServiceUserError::InvalidHandle(_)) => Ok(DeviceHandleCheck::Invalid),
            Err(e) => Err(ServerFnError::new(e.to_string())),
        }
    }
    #[cfg(not(feature = "ssr"))]
    {
        let _ = handle;
        Err(ServerFnError::new("server only"))
    }
}

/// Allow the device, as one of the viewer's service users or a new one. Needs a fresh
/// authenticator code.
#[uf_product_macros::server(step_up = "fresh")]
pub async fn approve_device(
    /// The code.
    user_code: String,
    /// What the person picked.
    approval: DeviceApproval,
    /// Fresh authenticator code confirming it.
    totp_code: String,
) -> Result<DeviceApproved, ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        use lepton_auth::device_signin::{ActAs, ApproveDevice};
        use lepton_auth::service_users::NewServiceUser;
        use lepton_identity::service_users::ServiceUserId;
        use lepton_identity::tokens::{ApiScope, TokenLifetime};

        // Lepton's approve checks the confirmation window this code opens.
        lepton_auth::step_up::verify_totp_for_session(
            lepton_auth::step_up::StepUpScope::SensitiveMutation,
            &totp_code,
        )
        .await
        .map_err(|e| e.to_server_fn_error())?;
        let v = ssr::session().await?;
        let DeviceApproval {
            act_as,
            new_name,
            new_handle,
            scopes,
            days,
            expires_at,
        } = approval;
        let parsed: Vec<ApiScope> = scopes
            .iter()
            .map(|k| {
                ApiScope::parse(k)
                    .map_err(|_| ServerFnError::new("reason_class=scopes: unknown scope"))
            })
            .collect::<Result<_, _>>()?;
        let lifetime = match days {
            90 => TokenLifetime::Days90,
            _ => TokenLifetime::Days30,
        };
        let existing = act_as
            .as_deref()
            .map(|id| {
                ServiceUserId::parse(id)
                    .map_err(|_| ServerFnError::new("reason_class=not_found: service user"))
            })
            .transpose()?;
        let act_as = match &existing {
            Some(id) => ActAs::Existing(id),
            None => ActAs::New(NewServiceUser {
                handle: new_handle.trim(),
                display_name: new_name.trim(),
                description: None,
            }),
        };
        let device = lepton_auth::device_signin::approve_device(
            &v,
            ApproveDevice {
                user_code: &user_code,
                act_as,
                scopes: &parsed,
                lifetime,
            },
        )
        .await
        .map_err(|e| {
            if matches!(e, lepton_auth::device_signin::DeviceSigninError::NotFound)
                && chrono::Utc::now().timestamp() >= expires_at
            {
                ServerFnError::new("reason_class=expired: the code has expired")
            } else {
                ssr::err("approve", &e)
            }
        })?;
        let service_user_id = device
            .service_user()
            .map(|rid| rid.id().to_string())
            .unwrap_or_default();
        let handle = match ServiceUserId::parse(&service_user_id) {
            Ok(id) => lepton_auth::service_users::get_service_user(&v, &id)
                .await
                .map(|s| s.handle().clone())
                .unwrap_or_default(),
            Err(_) => String::new(),
        };
        tracing::info!(target: "lepton_auth_app.device", lifetime_days = days, scope_count = parsed.len(), "device allowed");
        Ok(DeviceApproved {
            service_user_id,
            handle,
        })
    }
    #[cfg(not(feature = "ssr"))]
    {
        let _ = (user_code, approval, totp_code);
        Err(ServerFnError::new("server only"))
    }
}

/// Refuse the device; its next poll hears it was denied.
#[uf_product_macros::server]
pub async fn deny_device(
    /// The code.
    user_code: String,
) -> Result<(), ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        let v = ssr::session().await?;
        lepton_auth::device_signin::deny_device(&v, &user_code)
            .await
            .map_err(|e| ssr::err("deny", &e))?;
        tracing::info!(target: "lepton_auth_app.device", "device denied");
        Ok(())
    }
    #[cfg(not(feature = "ssr"))]
    {
        let _ = user_code;
        Err(ServerFnError::new("server only"))
    }
}

fn reason_class(raw: &str) -> &str {
    raw.split("reason_class=")
        .nth(1)
        .and_then(|rest| rest.split([':', ' ']).next())
        .unwrap_or("")
}

/// Explain an Allow or Deny failure without showing server text.
fn approve_error(raw: &str) -> &'static str {
    if raw.contains("totp_enrollment_required") {
        return "Set up an authenticator in Account Settings before this action.";
    }
    if raw.contains("STEP_UP:") {
        return "Confirm it's you with your authenticator code, then try again.";
    }
    match reason_class(raw) {
        "paused" => "That service user is paused. Resume it first, or pick another.",
        "quota" => "That service user has all the tokens it may hold. Sign out a device or revoke a token first, or pick another.",
        "forbidden" => "Only service users you own can be picked.",
        "scopes" => "Tick at least one API it can call.",
        "handle_taken" => "That handle is taken. Try another.",
        "handle" | "profile" => "Check the name and handle. Handles use 3 to 32 lowercase letters, numbers or single dashes.",
        "permission" => "You can't create service users yet. Request access to the Service user creators group.",
        "not_configured" => "Device sign-in isn't available on this site yet.",
        "session" | "actor" => "Sign in again to allow this device.",
        _ => "Something went wrong. Nothing was changed. Try again.",
    }
}

/// Explain a code lookup failure.
fn lookup_error(raw: &str) -> &'static str {
    match reason_class(raw) {
        "not_found" => "That code doesn't match a sign-in request. Check it against your terminal.",
        "locked" => "Too many wrong codes. Wait a few minutes, then try again.",
        "session" | "actor" => "Sign in again to sign in a device.",
        _ => "Something went wrong. Try again.",
    }
}

fn query_param(search: &str, key: &str) -> String {
    let trimmed = search.trim_start_matches('?');
    url::form_urlencoded::parse(trimmed.as_bytes())
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}

/// Where the page is.
#[derive(Clone, Debug, PartialEq)]
enum Stage {
    Enter,
    Confirm(DeviceRequestView),
    Approved {
        device: String,
        approved: DeviceApproved,
        scopes: Vec<String>,
        days: u32,
    },
    Denied,
    Expired,
    Used,
}

/// `/auth/device` page.
#[component]
pub fn DeviceSigninPage() -> impl IntoView {
    // Not RequireAuthenticated: its sign-in gate is a dialog that mounts while the session
    // loads and is disposed once it resolves, and Orbital's focus trap then panics on the
    // disposed dialog. A plain prompt opens the shell's sign-in dialog instead, which
    // returns to this page with the code still in the URL.
    let auth = uf_product::use_auth_state();
    let signed_in =
        Memo::new(move |_| matches!(auth.get(), uf_product::AuthSession::Authenticated(_)));
    view! {
        <AuthPageShell>
            <Show when=move || signed_in.get() fallback=|| view! { <SignInFirst /> }>
                <DeviceSignin />
            </Show>
        </AuthPageShell>
    }
}

/// Shown to someone signed out: sign in, then this page carries on with the code.
#[component]
fn SignInFirst() -> impl IntoView {
    let dialog = uf_product::use_auth_dialog_controller();
    view! {
        <ContentContainer max_width="640px".to_string() data_testid="device-signin-page".to_string()>
            <Card>
                <CardHeader><Subtitle2>"Sign in a device"</Subtitle2></CardHeader>
                <CardContent>
                    <div data-testid="device-sign-in-first">
                        <Flex vertical=true gap=FlexGap::Medium>
                            <Body1>"Sign in to allow the device. You'll come back here with its code."</Body1>
                            <Flex>
                                <Button
                                    appearance=ButtonAppearance::Primary
                                    on_click=Callback::new(move |_| {
                                        if let Some(dialog) = dialog {
                                            dialog.open_signin();
                                        }
                                    })
                                >
                                    "Sign in"
                                </Button>
                            </Flex>
                        </Flex>
                    </div>
                </CardContent>
            </Card>
        </ContentContainer>
    }
}

#[component]
fn DeviceSignin() -> impl IntoView {
    let location = use_location();
    let initial = query_param(&location.search.get_untracked(), "user_code");
    let stage = RwSignal::new(Stage::Enter);
    let code = RwSignal::new(initial);
    let restart = Callback::new(move |()| {
        code.set(String::new());
        stage.set(Stage::Enter);
    });
    view! {
        <ContentContainer max_width="640px".to_string() data_testid="device-signin-page".to_string()>
            <Card>
                <CardHeader><Subtitle2>"Sign in a device"</Subtitle2></CardHeader>
                <CardContent>
                    {move || match stage.get() {
                        Stage::Enter => view! { <EnterCode code=code stage=stage /> }.into_any(),
                        Stage::Confirm(request) => view! { <Confirm request=request stage=stage /> }.into_any(),
                        Stage::Approved { device, approved, scopes, days } => view! {
                            <Approved device=device approved=approved scopes=scopes days=days />
                        }.into_any(),
                        Stage::Denied => view! {
                            <div data-testid="device-denied">
                                <Flex vertical=true gap=FlexGap::Medium>
                                    <MessageBar intent=MessageBarIntent::Info>"You denied the sign-in. The terminal says it was refused, and nothing was saved."</MessageBar>
                                    <AnotherCode restart=restart />
                                </Flex>
                            </div>
                        }.into_any(),
                        Stage::Expired => view! {
                            <div data-testid="device-expired">
                                <Flex vertical=true gap=FlexGap::Medium>
                                    <MessageBar intent=MessageBarIntent::Warning>"This code has expired. Codes work for 10 minutes."</MessageBar>
                                    <Body1>"Run the command again in your terminal to get a new code."</Body1>
                                    <AnotherCode restart=restart />
                                </Flex>
                            </div>
                        }.into_any(),
                        Stage::Used => view! {
                            <div data-testid="device-used">
                                <Flex vertical=true gap=FlexGap::Medium>
                                    <MessageBar intent=MessageBarIntent::Warning>"This code was already used."</MessageBar>
                                    <Body1>"If you didn't approve it, check Devices and sign out anything you don't know."</Body1>
                                    <Flex gap=FlexGap::Medium align=FlexAlign::Center>
                                        <Link href="/user/devices".to_string()>"Open Devices"</Link>
                                        <AnotherCode restart=restart />
                                    </Flex>
                                </Flex>
                            </div>
                        }.into_any(),
                    }}
                </CardContent>
            </Card>
        </ContentContainer>
    }
}

#[component]
fn AnotherCode(restart: Callback<()>) -> impl IntoView {
    view! {
        <div data-testid="device-again">
            <Button on_click=Callback::new(move |_| restart.run(()))>"Enter another code"</Button>
        </div>
    }
}

#[component]
fn EnterCode(code: RwSignal<String>, stage: RwSignal<Stage>) -> impl IntoView {
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let submit = move || {
        let typed = code.get_untracked();
        if typed.trim().is_empty() {
            return;
        }
        error.set(None);
        busy.set(true);
        spawn_local_scoped(async move {
            let result = lookup_device_request(typed).await;
            busy.set(false);
            match result {
                Ok(request) => stage.set(Stage::Confirm(request)),
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };
    view! {
        <div data-testid="device-enter">
            <Flex vertical=true gap=FlexGap::Medium>
                <Body1>"Enter the code your terminal shows."</Body1>
                <div data-testid="device-code">
                    <Field label="Code" required=true>
                        <Input
                            bind=InputBind { name: "user_code".into(), ..InputBind::new(code) }
                            appearance=InputAppearance::with_placeholder("XXXX-XXXX")
                        />
                    </Field>
                </div>
                {move || error.get().map(|e| view! {
                    <div data-testid="device-code-error" role="alert">
                        <MessageBar intent=MessageBarIntent::Error>{lookup_error(&e)}</MessageBar>
                    </div>
                })}
                <MessageBar intent=MessageBarIntent::Warning>
                    "Only enter a code from a command you ran yourself. Someone who sends you a code is asking for your account."
                </MessageBar>
                <Flex>
                    <div data-testid="device-continue">
                        <Button
                            appearance=ButtonAppearance::Primary
                            disabled=Signal::derive(move || busy.get() || code.with(|c| c.trim().is_empty()))
                            on_click=Callback::new(move |_| submit())
                        >
                            "Continue"
                        </Button>
                    </div>
                </Flex>
            </Flex>
        </div>
    }
}

fn radio_label(c: &DeviceActsAs) -> String {
    if c.unavailable.is_some() {
        format!("@{} · {} (can't use now)", c.handle, c.display_name)
    } else {
        format!(
            "@{} · {} ({} of {} tokens)",
            c.handle, c.display_name, c.used, c.limit
        )
    }
}

fn unavailable_reasons(choices: &[DeviceActsAs]) -> Option<String> {
    let parts: Vec<String> = choices
        .iter()
        .filter_map(|c| match c.unavailable.as_deref() {
            Some("paused") => Some(format!("@{}: it's paused; resume it first", c.handle)),
            Some(_) => Some(format!(
                "@{}: it has {} of {} tokens; sign out a device or revoke a token first",
                c.handle, c.used, c.limit
            )),
            None => None,
        })
        .collect();
    (!parts.is_empty()).then(|| format!("{}.", parts.join(". ")))
}

/// What to call a device's new service user: "mei-laptop" reads "Mei laptop".
fn name_from_device(device: &str) -> String {
    let spaced = device.replace(['-', '_'], " ");
    let mut chars = spaced.trim().chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

const NEW: &str = "new";

#[component]
fn Confirm(request: DeviceRequestView, stage: RwSignal<Stage>) -> impl IntoView {
    let usable: Vec<&DeviceActsAs> = request
        .choices
        .iter()
        .filter(|c| c.unavailable.is_none())
        .collect();
    let first_pick = usable
        .first()
        .map(|c| c.id.clone())
        .or_else(|| request.can_create.then(|| NEW.to_string()));
    let picked = RwSignal::new(first_pick);
    let ttl = RwSignal::new(Some("90".to_string()));
    let new_name = RwSignal::new(name_from_device(&request.device_name));
    let new_handle = RwSignal::new(request.suggested_handle.clone());
    let handle_state = RwSignal::new(None::<DeviceHandleCheck>);
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let ticks: Vec<(DeviceScopeOption, RwSignal<bool>)> = request
        .scopes
        .iter()
        .map(|s| {
            (
                s.clone(),
                RwSignal::new(request.requested_scopes.contains(&s.key)),
            )
        })
        .collect();
    let ticks = StoredValue::new(ticks);
    let ticked = move || {
        ticks.with_value(|all| {
            all.iter()
                .filter(|(_, on)| on.get())
                .map(|(s, _)| s.key.clone())
                .collect::<Vec<_>>()
        })
    };
    let none_ticked = Signal::derive(move || ticked().is_empty());
    // The error waits until someone unticks a box, so an untouched form isn't scolded.
    let touched = RwSignal::new(false);
    Effect::new(move |seen: Option<()>| {
        let _ = ticked();
        if seen.is_some() {
            touched.set(true);
        }
    });
    let show_none = Signal::derive(move || touched.get() && none_ticked.get());

    // Check the handle as it's typed, the same way the create flow does.
    Effect::new(move |_| {
        let typed = new_handle.get();
        if typed.trim().is_empty() || picked.with(|p| p.as_deref() != Some(NEW)) {
            handle_state.set(None);
            return;
        }
        spawn_local_scoped(async move {
            if let Ok(check) = check_device_handle(typed.clone()).await {
                if new_handle.get_untracked() == typed {
                    handle_state.set(Some(check));
                }
            }
        });
    });

    let can_use_anything = request.can_create || !usable.is_empty();
    let reasons = unavailable_reasons(&request.choices);
    let requested_api = request
        .requested_scopes
        .first()
        .and_then(|k| k.split(':').next())
        .map(|api| {
            let mut c = api.chars();
            c.next().map_or_else(String::new, |f| {
                f.to_uppercase().chain(c).collect::<String>()
            })
        });
    let scope_hint = requested_api.map_or_else(
        || "Tick only what the device needs.".to_string(),
        |api| format!("The CLI asked for {api}. Untick anything it doesn't need."),
    );
    let code_text = request.user_code.clone();
    let device = request.device.clone();
    let asked_from = request.asked_from.clone();
    let expires_at = request.expires_at;
    let can_allow = Signal::derive(move || {
        can_use_anything
            && !busy.get()
            && picked.with(Option::is_some)
            && !none_ticked.get()
            && (picked.with(|p| p.as_deref() != Some(NEW))
                || (!new_name.with(|n| n.trim().is_empty())
                    && !new_handle.with(|h| h.trim().is_empty())))
    });

    let radio_choices = request.choices.clone();
    let choice_handles: Vec<(String, String)> = request
        .choices
        .iter()
        .map(|c| (c.id.clone(), c.handle.clone()))
        .collect();
    let user_code = request.user_code.clone();
    let deny = {
        let user_code = user_code.clone();
        move |_| {
            error.set(None);
            busy.set(true);
            let code = user_code.clone();
            spawn_local_scoped(async move {
                let result = deny_device(code).await;
                busy.set(false);
                match result {
                    Ok(()) => stage.set(Stage::Denied),
                    Err(e) if reason_class(&e.to_string()) == "not_found" => {
                        stage.set(Stage::Expired)
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
            });
        }
    };
    let allow = {
        let device = device.clone();
        move |_| {
            let Some(pick) = picked.get_untracked() else {
                return;
            };
            error.set(None);
            busy.set(true);
            let act_as = (pick != NEW).then(|| pick.clone());
            let as_handle = act_as.as_ref().map_or_else(
                || new_handle.get_untracked(),
                |id| {
                    choice_handles
                        .iter()
                        .find(|(cid, _)| cid == id)
                        .map(|(_, h)| h.clone())
                        .unwrap_or_default()
                },
            );
            let scopes = ticks.with_value(|all| {
                all.iter()
                    .filter(|(_, on)| on.get_untracked())
                    .map(|(s, _)| s.key.clone())
                    .collect::<Vec<_>>()
            });
            let days = if ttl.get_untracked().as_deref() == Some("30") {
                30
            } else {
                90
            };
            let (name, handle) = (new_name.get_untracked(), new_handle.get_untracked());
            let step_up = lepton_auth_ui::StepUpRequest {
                title: "Confirm it's you".to_string(),
                description: Some(format!(
                    "Enter the code from your authenticator app to sign in {device} as @{as_handle}."
                )),
                action: None,
                policy: lepton_auth_ui::StepUpPolicy::Totp,
            };
            let done = RwSignal::new(None::<DeviceApproved>);
            let device = device.clone();
            let shown_scopes = scopes.clone();
            run_with_fresh_code(
                step_up,
                Callback::new(move |()| {
                    busy.set(false);
                    if let Some(approved) = done.get_untracked() {
                        stage.set(Stage::Approved {
                            device: device.clone(),
                            approved,
                            scopes: shown_scopes.clone(),
                            days,
                        });
                    }
                }),
                Callback::new(move |raw: String| {
                    busy.set(false);
                    if reason_class(&raw) == "expired" {
                        stage.set(Stage::Expired);
                    } else if reason_class(&raw) == "not_found" {
                        stage.set(Stage::Used);
                    } else {
                        error.set(Some(raw));
                    }
                }),
                {
                    let user_code = user_code.clone();
                    move |totp: String| {
                        let (code, act_as, name, handle, scopes) = (
                            user_code.clone(),
                            act_as.clone(),
                            name.clone(),
                            handle.clone(),
                            scopes.clone(),
                        );
                        async move {
                            let approval = DeviceApproval {
                                act_as,
                                new_name: name,
                                new_handle: handle,
                                scopes,
                                days,
                                expires_at,
                            };
                            let approved = approve_device(code, approval, totp).await?;
                            done.set(Some(approved));
                            Ok(())
                        }
                    }
                },
            );
        }
    };

    let scope_rows = ticks.with_value(|all| {
        all.iter()
            .map(|(s, on)| {
                let test_id = format!("device-scope-{}", s.key);
                view! {
                    <div data-testid=test_id>
                        <Checkbox checked=*on label=s.label.clone() size=Signal::from(CheckboxSize::Medium) />
                    </div>
                }
            })
            .collect_view()
    });

    view! {
        <div data-testid="device-confirm">
            <Flex vertical=true gap=FlexGap::Medium>
                <Body1>"Allow this device to sign in?"</Body1>
                <Fact label="Device" test_id="device-fact-device"><Body1>{device.clone()}</Body1></Fact>
                {asked_from.map(|from| view! {
                    <Fact label="Asked from" test_id="device-fact-from"><Body1>{from}</Body1></Fact>
                })}
                {if can_use_anything {
                    view! {
                        <Fact label="Code" test_id="device-fact-code">
                            <Flex gap=FlexGap::Small align=FlexAlign::Center>
                                <Code text=code_text.clone() />
                                <Badge appearance=BadgeAppearance::Outline>"Matches your terminal?"</Badge>
                            </Flex>
                        </Fact>
                        <div data-testid="device-acts-as">
                            <Field label="Acts as">
                                <Flex vertical=true gap=FlexGap::Small>
                                    <RadioGroup bind=RadioGroupBind::from(picked)>
                                        // Built here so each Radio sits under its RadioGroup.
                                        {radio_choices.iter().map(choice_radio).collect_view()}
                                        {request.can_create.then(|| view! {
                                            <div data-testid="device-pick-new">
                                                <Radio value=NEW.to_string() label="New service user for this device (starts with no groups)".to_string() />
                                            </div>
                                        })}
                                    </RadioGroup>
                                    {reasons.map(|r| view! { <div data-testid="device-pick-reasons"><Caption2>{r}</Caption2></div> })}
                                    <Caption2>"Only service users you own are listed. Nobody else can sign a device in as them."</Caption2>
                                </Flex>
                            </Field>
                        </div>
                        <Show when=move || picked.with(|p| p.as_deref() == Some(NEW))>
                            <Flex gap=FlexGap::Medium wrap=FlexWrap::Wrap>
                                <div data-testid="device-new-name">
                                    <Field label="Display name" required=true>
                                        <Input bind=InputBind { name: "display_name".into(), ..InputBind::new(new_name) } />
                                    </Field>
                                </div>
                                <div data-testid="device-new-handle">
                                    <Field label="Handle" required=true>
                                        <Flex vertical=true gap=FlexGap::Small>
                                            <Input bind=InputBind { name: "handle".into(), ..InputBind::new(new_handle) } />
                                            {move || handle_state.get().map(|state| {
                                                let h = new_handle.get_untracked();
                                                let text = match state {
                                                    DeviceHandleCheck::Free => format!("@{h} is free."),
                                                    DeviceHandleCheck::Taken(Some(s)) => format!("@{h} is taken. Try @{s}."),
                                                    DeviceHandleCheck::Taken(None) => format!("@{h} is taken."),
                                                    DeviceHandleCheck::Invalid => "Handles use 3 to 32 lowercase letters, numbers or single dashes.".to_string(),
                                                };
                                                view! { <div data-testid="device-new-handle-check"><Caption2>{text}</Caption2></div> }
                                            })}
                                        </Flex>
                                    </Field>
                                </div>
                            </Flex>
                        </Show>
                        <Field label="APIs it can call">
                            <Flex vertical=true gap=FlexGap::Small>
                                {scope_rows}
                                <Caption2>{scope_hint.clone()}</Caption2>
                                <Show when=move || show_none.get()>
                                    <div data-testid="device-scope-none" role="alert">
                                        <MessageBar intent=MessageBarIntent::Error>"Tick at least one API it can call."</MessageBar>
                                    </div>
                                </Show>
                            </Flex>
                        </Field>
                        <div data-testid="device-ttl">
                            <Field label="Stays signed in for">
                                <Flex vertical=true gap=FlexGap::Small>
                                    <RadioGroup bind=RadioGroupBind::from(ttl) layout=RadioGroupLayout::Horizontal>
                                        <Radio value="30".to_string() label="30 days".to_string() />
                                        <Radio value="90".to_string() label="90 days".to_string() />
                                    </RadioGroup>
                                    <Caption2>"Sign it out any time from Settings, Devices."</Caption2>
                                </Flex>
                            </Field>
                        </div>
                    }.into_any()
                } else {
                    let request_open = RwSignal::new(false);
                    let request_sent = RwSignal::new(false);
                    view! {
                        <div data-testid="device-no-service-user">
                            <EmptyState
                                icon=icondata::AiLockOutlined
                                message="Devices sign in as one of your service users"
                                description="You don't have one, and you can't create one yet. Members of Service user creators can."
                            >
                                <EmptyStateCallToAction slot:call_to_action>
                                    <div data-testid="device-request-access">
                                        {move || if request_sent.get() {
                                            view! { <RequestSentNotice /> }.into_any()
                                        } else {
                                            view! {
                                                <Button on_click=Callback::new(move |_| request_open.set(true))>
                                                    "Request access"
                                                </Button>
                                            }.into_any()
                                        }}
                                    </div>
                                </EmptyStateCallToAction>
                            </EmptyState>
                            <PermissionRequestDialog
                                open=request_open
                                port=std::sync::Arc::new(ServiceUserCreatorsRequestPort)
                                target=PermissionRequestTarget::group(
                                    SERVICE_USER_CREATORS_GROUP,
                                    SERVICE_USER_CREATORS_GROUP,
                                )
                                require_reason=true
                                on_sent=Callback::new(move |()| request_sent.set(true))
                            />
                        </div>
                    }.into_any()
                }}
                <MessageBar intent=MessageBarIntent::Info>
                    "It never gets your own access. It can do only what the service user can do, and only through the APIs you tick. For a tool that should act as you, make a personal token under Your tokens."
                </MessageBar>
                {move || error.get().map(|e| {
                    let no_authenticator = e.contains("totp_enrollment_required");
                    view! {
                        <div data-testid="device-error" role="alert">
                            <Flex vertical=true gap=FlexGap::Small>
                                <MessageBar intent=if no_authenticator { MessageBarIntent::Warning } else { MessageBarIntent::Error }>
                                    {approve_error(&e)}
                                </MessageBar>
                                {no_authenticator.then(|| view! { <Link href="/user/account-settings".to_string()>"Open settings"</Link> })}
                            </Flex>
                        </div>
                    }
                })}
                <Flex gap=FlexGap::Small>
                    <div data-testid="device-deny">
                        <Button disabled=Signal::derive(move || busy.get() || !can_use_anything) on_click=Callback::new(deny)>
                            "Deny"
                        </Button>
                    </div>
                    <div data-testid="device-allow">
                        <Button
                            appearance=ButtonAppearance::Primary
                            disabled=Signal::derive(move || !can_allow.get())
                            on_click=Callback::new(allow)
                        >
                            {move || if busy.get() { "Allowing…" } else { "Allow" }}
                        </Button>
                    </div>
                </Flex>
            </Flex>
        </div>
    }
}

/// One "Acts as" radio; a switched-off choice sits in a disabled fieldset, since Orbital's
/// Radio has no disabled prop. Call it inside the RadioGroup's children.
fn choice_radio(c: &DeviceActsAs) -> AnyView {
    let test_id = format!("device-pick-{}", c.handle);
    let label = radio_label(c);
    if c.unavailable.is_some() {
        view! {
            <fieldset disabled=true aria-disabled="true" data-testid=test_id style="border: 0; margin: 0; padding: 0; min-width: 0;">
                <Radio value=c.id.clone() label=label />
            </fieldset>
        }
        .into_any()
    } else {
        view! { <div data-testid=test_id><Radio value=c.id.clone() label=label /></div> }.into_any()
    }
}

#[component]
fn Fact(label: &'static str, test_id: &'static str, children: Children) -> impl IntoView {
    view! {
        <div data-testid=test_id>
            <Flex vertical=true>
                <Caption1Strong>{label}</Caption1Strong>
                {children()}
            </Flex>
        </div>
    }
}

#[component]
fn Approved(
    device: String,
    approved: DeviceApproved,
    scopes: Vec<String>,
    days: u32,
) -> impl IntoView {
    let apis = {
        let mut names: Vec<String> = Vec::new();
        for key in &scopes {
            let api = key.split(':').next().unwrap_or(key);
            let mut c = api.chars();
            let name: String = c
                .next()
                .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect());
            if !names.contains(&name) {
                names.push(name);
            }
        }
        match names.as_slice() {
            [] => String::new(),
            [one] => one.clone(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        }
    };
    let handle = approved.handle.clone();
    let su_href = format!("/user/service-users/{}", approved.service_user_id);
    view! {
        <div data-testid="device-approved">
            <Flex vertical=true gap=FlexGap::Medium>
                <MessageBar intent=MessageBarIntent::Success>{format!("{device} is signed in as @{handle}.")}</MessageBar>
                <Body1>{format!("It can call {apis} with what @{handle} holds, for {days} days. You can close this tab.")}</Body1>
                <Flex gap=FlexGap::Medium>
                    <span data-testid="device-open-devices"><Link href="/user/devices".to_string()>"Open Devices"</Link></span>
                    <span data-testid="device-open-service-user"><Link href=su_href>{format!("Open @{handle}")}</Link></span>
                </Flex>
                <Caption1>"Its token works from the device's next check-in."</Caption1>
            </Flex>
        </div>
    }
}

/// Open the step-up dialog, then run `action` with the code typed. A wrong or reused code
/// keeps the dialog open; `on_ok` runs after success and `on_err` gets the server's message
/// for any other failure.
fn run_with_fresh_code<F, Fut>(
    step_up: lepton_auth_ui::StepUpRequest,
    on_ok: Callback<()>,
    on_err: Callback<String>,
    action: F,
) where
    F: Fn(String) -> Fut + Clone + Send + Sync + 'static,
    Fut: std::future::Future<Output = Result<(), ServerFnError>> + 'static,
{
    use lepton_auth_ui::{use_step_up_controller, StepUpFactors};

    let Some(ctrl) = use_step_up_controller() else {
        on_err.run("STEP_UP:step_up_unavailable".to_string());
        return;
    };
    ctrl.request(
        step_up,
        Callback::new(move |factors: StepUpFactors| {
            let action = action.clone();
            spawn_local_scoped(async move {
                match action(factors.totp_code).await {
                    Ok(()) => {
                        ctrl.complete_success();
                        on_ok.run(());
                    }
                    Err(e) => {
                        let message = e.to_string();
                        if message.contains("STEP_UP:")
                            && !message.contains("totp_enrollment_required")
                        {
                            ctrl.report_error(message);
                        } else {
                            ctrl.complete_success();
                            on_err.run(message);
                        }
                    }
                }
            });
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(handle: &str, used: usize, unavailable: Option<&str>) -> DeviceActsAs {
        DeviceActsAs {
            id: handle.into(),
            handle: handle.into(),
            display_name: "Name".into(),
            used,
            limit: 5,
            unavailable: unavailable.map(str::to_string),
        }
    }

    #[test]
    fn radio_labels_and_reasons_read_like_the_mock() {
        assert_eq!(
            radio_label(&choice("ci-deploy", 2, None)),
            "@ci-deploy · Name (2 of 5 tokens)"
        );
        assert_eq!(
            radio_label(&choice("release-notes", 0, Some("paused"))),
            "@release-notes · Name (can't use now)"
        );
        assert_eq!(
            unavailable_reasons(&[
                choice("home-dashboard", 5, Some("token_limit")),
                choice("release-notes", 0, Some("paused")),
            ])
            .as_deref(),
            Some("@home-dashboard: it has 5 of 5 tokens; sign out a device or revoke a token first. @release-notes: it's paused; resume it first.")
        );
        assert_eq!(unavailable_reasons(&[choice("a", 0, None)]), None);
    }

    #[test]
    fn errors_never_echo_server_text() {
        assert!(lookup_error("reason_class=not_found").contains("doesn't match"));
        assert!(lookup_error("reason_class=locked").contains("Too many"));
        assert!(approve_error("reason_class=quota: limit 10").contains("all the tokens"));
        assert!(approve_error("reason_class=paused").contains("paused"));
        assert!(
            approve_error("STEP_UP:totp_enrollment_required").contains("Set up an authenticator")
        );
        assert!(approve_error("db at /var/x").starts_with("Something went wrong"));
    }

    #[test]
    fn new_service_user_name_comes_from_the_device() {
        assert_eq!(name_from_device("mei-laptop"), "Mei laptop");
        assert_eq!(name_from_device("ci_runner_3"), "Ci runner 3");
        assert_eq!(name_from_device(""), "");
    }
}

#[cfg(test)]
mod render_tests {
    use super::*;

    fn request(choices: Vec<DeviceActsAs>) -> DeviceRequestView {
        DeviceRequestView {
            user_code: "ABCD-EFGH".into(),
            device: "uf CLI 0.4 on dev".into(),
            device_name: "dev".into(),
            asked_from: Some("Linux · 203.0.113.24".into()),
            requested_scopes: vec!["magnon:read".into()],
            scopes: vec![DeviceScopeOption {
                key: "magnon:read".into(),
                label: "Magnon: Read tasks and projects".into(),
            }],
            choices,
            can_create: true,
            suggested_handle: "dev".into(),
            expires_at: 0,
        }
    }

    #[test]
    fn confirm_renders_owned_service_users_and_switched_off_ones() {
        let choices = vec![
            DeviceActsAs {
                id: "u1".into(),
                handle: "ci-deploy".into(),
                display_name: "CI deploy".into(),
                used: 2,
                limit: 10,
                unavailable: None,
            },
            DeviceActsAs {
                id: "u2".into(),
                handle: "release-notes".into(),
                display_name: "Release notes".into(),
                used: 0,
                limit: 10,
                unavailable: Some("paused".into()),
            },
        ];
        let html = Owner::new().with(|| {
            let stage = RwSignal::new(Stage::Enter);
            view! { <Confirm request=request(choices) stage=stage /> }.to_html()
        });
        assert!(
            html.contains("@ci-deploy · CI deploy (2 of 10 tokens)"),
            "{html}"
        );
        assert!(
            html.contains("@release-notes · Release notes (can&#39;t use now)")
                || html.contains("(can't use now)")
        );
        assert!(html.contains("device-pick-new"));
    }

    #[test]
    fn no_service_user_and_cant_create_offers_a_request_button() {
        let mut none = request(Vec::new());
        none.can_create = false;
        let html = Owner::new().with(|| {
            let stage = RwSignal::new(Stage::Enter);
            // The request dialog's portal reads Orbital's theme, which the host shell provides.
            view! {
                <orbital_theme::OrbitalThemeProvider>
                    <Confirm request=none stage=stage />
                </orbital_theme::OrbitalThemeProvider>
            }
            .to_html()
        });
        assert!(html.contains("device-no-service-user"), "{html}");
        assert!(html.contains("Request access"), "{html}");
        assert!(!html.contains("/permission/groups"), "{html}");
        assert!(!html.contains("permission-request-sent"), "{html}");
    }
}
