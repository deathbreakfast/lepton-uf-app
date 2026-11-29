//! Get a token for a service user: step 3 of the create flow, and the "New token" page.
//!
//! Service user tokens are Lepton's
//! ([`lepton_auth::service_users::create_service_user_token`]). A token says which APIs it
//! can call (the scopes the host registered); what the service user may do comes only from
//! its groups, which this form shows read-only with a link to Change access on its page.

mod reveal;

use leptos::prelude::*;
use leptos_router::hooks::{use_navigate, use_params_map};
use serde::{Deserialize, Serialize};
use uf_product::components::{
    Body1, Body1Strong, Caption1, Caption2, ContentContainer, EmptyState, EmptyStateCallToAction,
    SkeletonItemSize, Subtitle2, Title3,
};
use uf_product::primitives::*;

pub use reveal::CopyButton;
pub use reveal::TokenReveal;

use super::error::friendly_error;
use super::list_page::ServiceUserBadge;
use super::needs_authenticator::{use_authenticator_missing, NeedsAuthenticator};
use super::server::get_service_user_row;
use super::step_up::spawn_with_fresh_code_as;
use super::types::{MintedTokenView, ServiceUserRow, ServiceUserState};
use crate::paths;
use crate::tokens::{
    lifetime_days, scope_signals, ticked, token_error, LifetimeChoice, ScopeFields, ScopeOption,
};

/// How a service user token came to be.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TokenKind {
    /// Someone made it on the service user's page.
    Manual,
    /// Issued to a signed-in device; carries the device's name.
    Device(String),
}

/// One of a service user's tokens that still works, as its page lists it. Never carries the
/// secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceUserTokenRow {
    /// Token id, for Revoke and Rotate.
    pub id: String,
    /// Where it's used, for example "Nightly CI".
    pub label: String,
    /// Made by hand, or issued to a device.
    pub kind: TokenKind,
    /// Scope keys it carries.
    pub scopes: Vec<String>,
    /// Day it was made, for example "Oct 5, 2026".
    pub created_on: String,
    /// Day it stops working.
    pub expires_on: String,
    /// Day it was last used, or `None` when it never was.
    pub last_used_on: Option<String>,
}

/// What the new token form needs: the host's APIs, the ones to tick first, and what the
/// service user holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenFormData {
    /// The APIs a token can call.
    pub scopes: Vec<ScopeOption>,
    /// Scope keys ticked when the form opens.
    pub preselected: Vec<String>,
    /// One line per group: "Metrics readers: Read events, Read metrics".
    pub can_do: Vec<String>,
}

/// Badge for how a token came to be.
#[component]
pub fn TokenKindBadge(
    /// The token's kind.
    kind: TokenKind,
) -> impl IntoView {
    let (color, text) = match kind {
        TokenKind::Manual => (BadgeColor::Subtle, "Made by hand".to_string()),
        TokenKind::Device(name) => (BadgeColor::Brand, format!("Device · {name}")),
    };
    view! {
        <span data-testid="token-kind-badge">
            <Badge appearance=BadgeAppearance::Tint size=BadgeSize::Small color=color>{text}</Badge>
        </span>
    }
}

#[cfg(feature = "ssr")]
pub mod ssr {
    use std::collections::HashMap;

    use lepton_identity::generated::ServiceUserTokenKind;
    use lepton_identity::service_users::ServiceUserId;
    use leptos::prelude::ServerFnError;
    use valence::Valence;

    use super::{ServiceUserTokenRow, TokenKind};
    use crate::service_users::server::ssr::service_user_err;
    use crate::tokens::display_day;
    use crate::tokens::ssr::{row_id, scope_keys};

    /// The service user's tokens that still work, newest first, each with its kind, and the
    /// day any of its tokens was last used.
    pub async fn live_tokens(
        v: &Valence,
        id: &ServiceUserId,
    ) -> Result<(Vec<ServiceUserTokenRow>, Option<String>), ServerFnError> {
        let rows = lepton_auth::service_users::list_service_user_tokens(v, id)
            .await
            .map_err(|e| service_user_err("tokens", &e))?;
        let devices: HashMap<String, String> =
            lepton_auth::device_signin::list_service_user_devices(v, id)
                .await
                .map(|list| {
                    list.into_iter()
                        .map(|d| (row_id(d.device.id()), d.device.name().clone()))
                        .collect()
                })
                .unwrap_or_default();
        let now = chrono::Utc::now();
        let last_used = rows
            .iter()
            .filter_map(|r| r.last_used_at())
            .max()
            .map(display_day);
        let mut live: Vec<_> = rows
            .iter()
            .filter(|r| r.revoked_at().is_none() && *r.expires_at() > now)
            .map(|r| {
                let kind = match (r.kind(), r.device_id()) {
                    (Some(ServiceUserTokenKind::Device), Some(device)) => TokenKind::Device(
                        devices
                            .get(device)
                            .cloned()
                            .unwrap_or_else(|| "signed out device".to_string()),
                    ),
                    _ => TokenKind::Manual,
                };
                (
                    *r.created_at(),
                    ServiceUserTokenRow {
                        id: row_id(r.id()),
                        label: r.label().clone(),
                        kind,
                        scopes: scope_keys(r.scopes()),
                        created_on: display_day(r.created_at()),
                        expires_on: display_day(r.expires_at()),
                        last_used_on: r.last_used_at().map(display_day),
                    },
                )
            })
            .collect();
        live.sort_by_key(|a| std::cmp::Reverse(a.0));
        Ok((live.into_iter().map(|(_, row)| row).collect(), last_used))
    }
}

/// The form's APIs, the ones to tick first, and the service user's groups.
#[uf_product_macros::server]
pub async fn token_form_context(
    /// Service user id.
    service_user_id: String,
    /// Access choice keys picked in step 2 of the create flow, comma-separated; their scopes
    /// start ticked. A string rather than a list, since an empty list doesn't survive the
    /// form encoding server functions use.
    preselected: String,
) -> Result<TokenFormData, ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        use super::server::ssr;

        let (v, _) = ssr::session().await?;
        let id = ssr::parse_id(&service_user_id)?;
        lepton_auth::service_users::get_service_user(&v, &id)
            .await
            .map_err(|e| ssr::service_user_err("token_form", &e))?;
        let scopes: Vec<ScopeOption> = lepton_auth::scopes::registered_scopes()
            .iter()
            .map(|info| ScopeOption {
                key: info.scope.as_str().to_string(),
                label: info.label.clone(),
            })
            .collect();
        let preselected: Vec<String> = preselected
            .split(',')
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(str::to_string)
            .collect();
        let (mut ticked, mut can_do) = (Vec::new(), Vec::new());
        if let Some(backend) = crate::service_users::port::use_service_user_access_backend() {
            if let Ok(chosen) =
                crate::service_users::port::resolve_choices(backend.choices(), &preselected)
            {
                ticked = crate::service_users::port::token_scopes(&chosen)
                    .into_iter()
                    .filter(|key| scopes.iter().any(|s| s.key == *key))
                    .map(str::to_string)
                    .collect();
            }
            let groups = backend
                .service_user_groups(&v, &id)
                .await
                .map_err(|e| ssr::access_err("token_form", &e))?;
            let permissions = backend
                .service_user_permissions(&v, &id)
                .await
                .map_err(|e| ssr::access_err("token_form", &e))?;
            can_do = groups
                .iter()
                .map(|g| {
                    let mut names: Vec<String> = permissions
                        .iter()
                        .filter(|p| p.via_group == g.name)
                        .map(|p| {
                            if p.description.is_empty() {
                                p.name.clone()
                            } else {
                                p.description.clone()
                            }
                        })
                        .collect();
                    names.sort();
                    if names.is_empty() {
                        g.name.clone()
                    } else {
                        format!("{}: {}", g.name, names.join(", "))
                    }
                })
                .collect();
            can_do.sort();
        }
        Ok(TokenFormData {
            scopes,
            preselected: ticked,
            can_do,
        })
    }
    #[cfg(not(feature = "ssr"))]
    {
        let _ = (service_user_id, preselected);
        Err(ServerFnError::new("server only"))
    }
}

/// Make a token for the service user, by hand. Step 3 of the create flow, and the "New
/// token" page. Needs a fresh authenticator code. The response is the only time the
/// secret is sent.
#[uf_product_macros::server(step_up = "fresh")]
pub async fn create_service_user_token(
    /// Service user id.
    service_user_id: String,
    /// Where the token will be used, for example "Nightly CI".
    label: String,
    /// Scope keys it may call.
    scopes: Vec<String>,
    /// 30 or 90.
    days: u32,
    /// Fresh authenticator code confirming it.
    totp_code: String,
) -> Result<MintedTokenView, ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        use super::server::ssr;
        use crate::tokens::ssr::{lifetime, parse_scopes, row_id, scope_keys};
        use lepton_auth::service_users::NewServiceUserToken;
        use lepton_identity::generated::ServiceUserTokenKind;

        crate::tokens::ssr::confirm_code(&totp_code).await?;
        let (v, _) = ssr::session().await?;
        let id = ssr::parse_id(&service_user_id)?;
        let parsed = parse_scopes(&scopes)?;
        let service_user = lepton_auth::service_users::get_service_user(&v, &id)
            .await
            .map_err(|e| ssr::service_user_err("mint", &e))?;
        let created = lepton_auth::service_users::create_service_user_token(
            &v,
            &id,
            NewServiceUserToken {
                label: &label,
                scopes: &parsed,
                lifetime: lifetime(days)?,
                kind: ServiceUserTokenKind::Manual,
                device_id: None,
            },
        )
        .await
        .map_err(|e| ssr::service_user_err("mint", &e))?;
        let keys = scope_keys(created.row.scopes());
        tracing::info!(
            target: "lepton_app.service_users",
            service_user_id = id.as_str(),
            lifetime_days = days,
            scope_count = keys.len(),
            "service user token minted"
        );
        Ok(minted_view(
            &service_user,
            row_id(created.row.id()),
            created.token,
            keys,
            created.row.expires_at(),
        ))
    }
    #[cfg(not(feature = "ssr"))]
    {
        let _ = (service_user_id, label, scopes, days, totp_code);
        Err(ServerFnError::new("server only"))
    }
}

/// The reveal's view of a token just made, with the host's setup commands for the access
/// choices its scopes cover.
#[cfg(feature = "ssr")]
pub fn minted_view(
    service_user: &lepton_identity::generated::ServiceUserAccount,
    public_id: String,
    secret: String,
    scopes: Vec<String>,
    expires_at: &chrono::DateTime<chrono::Utc>,
) -> MintedTokenView {
    let setup = crate::service_users::port::use_service_user_access_backend()
        .map(|backend| {
            let covered: Vec<_> = backend
                .choices()
                .iter()
                .filter(|c| {
                    !c.token_scopes.is_empty()
                        && c.token_scopes.iter().all(|s| scopes.iter().any(|k| k == s))
                })
                .copied()
                .collect();
            backend.client_setup(service_user.handle(), &covered)
        })
        .unwrap_or_default();
    MintedTokenView {
        public_id,
        secret: super::types::RevealOnce::new(secret),
        expires_on: crate::tokens::display_day(expires_at),
        can_do: crate::tokens::scope_sentence(&scopes),
        scopes,
        setup,
    }
}

fn mint_request(handle: &str) -> lepton_auth_ui::StepUpRequest {
    lepton_auth_ui::StepUpRequest {
        title: "Confirm it's you".to_string(),
        description: Some(format!(
            "Enter the code from your authenticator app to make a token for @{handle}."
        )),
        policy: lepton_auth_ui::StepUpPolicy::Totp,
    }
}

/// Label, the APIs it can call, expiry and what the service user can do; then "Create
/// token".
#[component]
pub fn TokenForm(
    service_user: ServiceUserRow,
    preselected: Vec<String>,
    on_minted: Callback<MintedTokenView>,
) -> impl IntoView {
    let service_user_id = service_user.id.clone();
    let context_id = service_user_id.clone();
    let context = Resource::new(
        move || (context_id.clone(), preselected.join(",")),
        |(id, pre)| token_form_context(id, pre),
    );
    let handle = service_user.handle.clone();
    let title = format!("Get a token for @{handle}");
    view! {
        <Card>
            <CardHeader>
                <Subtitle2>{title}</Subtitle2>
                <CardHeaderDescription slot>
                    <Caption2>"Tools send this token to act as the service user."</Caption2>
                </CardHeaderDescription>
            </CardHeader>
            <Suspense fallback=|| view! {
                <CardContent><Skeleton><SkeletonItem size=Signal::from(SkeletonItemSize::S48) /></Skeleton></CardContent>
            }>
                {move || context.get().map(|res| match res {
                    Ok(ctx) => view! {
                        <Fields service_user_id=service_user_id.clone() handle=handle.clone() context=ctx on_minted=on_minted />
                    }.into_any(),
                    Err(e) => view! {
                        <CardContent>
                            <div data-testid="service-user-token-error">
                                <MessageBar intent=MessageBarIntent::Error>{friendly_error(&e.to_string())}</MessageBar>
                            </div>
                        </CardContent>
                    }.into_any(),
                })}
            </Suspense>
        </Card>
    }
}

#[component]
fn Fields(
    service_user_id: String,
    handle: String,
    context: TokenFormData,
    on_minted: Callback<MintedTokenView>,
) -> impl IntoView {
    let label = RwSignal::new(String::new());
    let ttl = RwSignal::new(Some("30".to_string()));
    let error = RwSignal::new(None::<String>);
    let picked = scope_signals(context.scopes, &context.preselected);
    let stored = StoredValue::new(picked.clone());
    let authenticator_missing = use_authenticator_missing();
    let can_submit = Signal::derive(move || {
        !label.with(|l| l.trim().is_empty())
            && stored.with_value(|p| !ticked(p).is_empty())
            && !authenticator_missing.get()
    });

    let change_href = format!("{}/{}#change-access", paths::SERVICE_USERS, service_user_id);
    let submit = {
        let handle = handle.clone();
        move |_| {
            error.set(None);
            let id = service_user_id.clone();
            let l = label.get_untracked();
            let keys = stored.with_value(|p| {
                p.iter()
                    .filter(|(_, on)| on.get_untracked())
                    .map(|(o, _)| o.key.clone())
                    .collect::<Vec<_>>()
            });
            let days = lifetime_days(ttl.get_untracked().as_deref());
            // The step-up dialog collects a fresh code; on success the reveal replaces this
            // form, so only a failure touches `error`.
            spawn_with_fresh_code_as(mint_request(&handle), error, on_minted, move |code| {
                let (id, l, keys) = (id.clone(), l.clone(), keys.clone());
                async move { create_service_user_token(id, l, keys, days, code).await }
            });
        }
    };

    let can_do_label = format!("What @{handle} can do");
    let can_do = if context.can_do.is_empty() {
        vec!["No groups yet, so it can't do anything.".to_string()]
    } else {
        context.can_do
    };

    view! {
        <CardContent>
            <Flex vertical=true gap=FlexGap::Medium>
                <div data-testid="service-user-token-label">
                    <Field label="Label" required=true>
                        <Input
                            bind=InputBind { name: "label".into(), ..InputBind::new(label) }
                            appearance=InputAppearance::with_placeholder("Claude Code on laptop")
                        />
                    </Field>
                </div>
                <ScopeFields
                    options=picked
                    hint="A request to any other API is refused, whatever the service user holds.".to_string()
                    test_prefix="service-user-token-scope"
                />
                <LifetimeChoice value=ttl label="Expires" test_id="service-user-token-ttl" />
                <div data-testid="service-user-token-can-do">
                    <Field label=can_do_label>
                        <Flex vertical=true gap=FlexGap::Small>
                            {can_do.into_iter().map(|line| view! { <Caption1>{line}</Caption1> }).collect_view()}
                            <Caption2>
                                "The token can do no more than this. "
                                <span data-testid="service-user-token-change-access">
                                    <Link href=change_href inline=true>"Change access"</Link>
                                </span>
                                " on its page."
                            </Caption2>
                        </Flex>
                    </Field>
                </div>
                <Show when=move || authenticator_missing.get()>
                    <NeedsAuthenticator action="create a token" />
                </Show>
                {move || error.get().map(|e| view! {
                    <div data-testid="service-user-token-error">
                        <MessageBar intent=MessageBarIntent::Error>{token_error(&e)}</MessageBar>
                    </div>
                })}
            </Flex>
        </CardContent>
        <CardFooter>
            <div data-testid="service-user-token-submit">
                <Button
                    appearance=ButtonAppearance::Primary
                    disabled=Signal::derive(move || !can_submit.get())
                    on_click=Callback::new(submit)
                >
                    "Create token"
                </Button>
            </div>
        </CardFooter>
    }
}

/// `/user/service-users/:service_user_id/token` page: a new token for an existing service user.
///
/// Wrap in [`uf_product::routes::RequireAuthenticated`] at the route.
#[component]
pub fn ServiceUserTokenPage() -> impl IntoView {
    let params = use_params_map();
    let service_user = Resource::new(
        move || params.with(|p| p.get("service_user_id").unwrap_or_default()),
        get_service_user_row,
    );
    view! {
        <ContentContainer max_width="900px".to_string() data_testid="service-user-token-page".to_string()>
            <Flex vertical=true gap=FlexGap::Large>
                <Title3>"New token"</Title3>
                <Suspense fallback=|| view! {
                    <Skeleton><SkeletonItem size=Signal::from(SkeletonItemSize::S48) /></Skeleton>
                }>
                    {move || service_user.get().map(|res| match res {
                        Ok(row) => view! { <ForServiceUser service_user=row /> }.into_any(),
                        Err(e) => view! { <NotFound raw=e.to_string() /> }.into_any(),
                    })}
                </Suspense>
            </Flex>
        </ContentContainer>
    }
}

#[component]
fn ForServiceUser(service_user: ServiceUserRow) -> impl IntoView {
    let minted = RwSignal::new(None::<MintedTokenView>);
    if service_user.state == ServiceUserState::Paused {
        return view! {
            <div data-testid="service-user-token-paused">
                <MessageBar intent=MessageBarIntent::Warning>
                    {format!("@{} is paused. Resume it to give it tokens.", service_user.handle)}
                </MessageBar>
            </div>
        }
        .into_any();
    }
    let handle = service_user.handle.clone();
    let for_label = format!("@{}", service_user.handle);
    view! {
        <Flex gap=FlexGap::Small align=FlexAlign::Center>
            <Body1>"For"</Body1>
            <Body1Strong>{for_label}</Body1Strong>
            <ServiceUserBadge />
        </Flex>
        {move || match minted.get() {
            Some(token) => view! {
                <TokenReveal handle=handle.clone() token=token />
            }.into_any(),
            None => view! {
                <TokenForm service_user=service_user.clone() preselected=Vec::new() on_minted=Callback::new(move |t| minted.set(Some(t))) />
            }.into_any(),
        }}
    }
    .into_any()
}

#[component]
fn NotFound(raw: String) -> impl IntoView {
    let navigate = use_navigate();
    let gone = raw.contains("reason_class=not_found");
    let (message, description) = if gone {
        (
            "Service user not found",
            "This service user doesn't exist, or it isn't yours to see.",
        )
    } else {
        ("Couldn't load this service user", friendly_error(&raw))
    };
    view! {
        <div data-testid="service-user-not-found">
            <EmptyState icon=icondata::AiQuestionCircleOutlined message=message description=description>
                <EmptyStateCallToAction slot:call_to_action>
                    <Button
                        appearance=ButtonAppearance::Secondary
                        on_click=Callback::new(move |_| navigate(paths::SERVICE_USERS, Default::default()))
                    >
                        "Back to service users"
                    </Button>
                </EmptyStateCallToAction>
            </EmptyState>
        </div>
    }
}
