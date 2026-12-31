//! `/user/tokens`: Your tokens. Personal tokens let a tool or an agent act as the person,
//! through the APIs they tick.
//!
//! Tokens are Lepton's ([`lepton_auth::tokens`]). The host registers the APIs a token can
//! call ([`lepton_auth::scopes`]); the form lists them, and the same list backs the service
//! user token form and the device sign-in page. Creating a token asks for the authenticator
//! code first. The secret shows once and lives only in a signal on this page.

use leptos::prelude::*;
use leptos::task::spawn_local_scoped;
use leptos_router::{lazy_route, LazyRoute};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use uf_product::components::{
    Body1, Caption1, Caption2, ContentContainer, EmptyState, RadioGroupLayout, SkeletonItemSize,
    Subtitle2, Title3,
};
use uf_product::primitives::*;

use crate::service_users::step_up::spawn_with_fresh_code_as;
use crate::service_users::token::CopyButton;
use crate::service_users::types::RevealOnce;

/// One API a token can call, as the host registered it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeOption {
    /// Scope key, for example `magnon:read`.
    pub key: String,
    /// Checkbox label, for example "Magnon: Read tasks and projects".
    pub label: String,
}

/// Badge text for a scope key: `magnon:read` reads "Magnon read", `magnon:write` "Magnon
/// change".
#[must_use]
pub fn scope_badge_text(key: &str) -> String {
    let (api, action) = key.split_once(':').unwrap_or((key, ""));
    let mut chars = api.chars();
    let api = chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect::<String>()
    });
    let action = match action {
        "write" => "change",
        other => other,
    };
    if action.is_empty() {
        api
    } else {
        format!("{api} {action}")
    }
}

/// The scopes a token carries, joined for a sentence: "Magnon read and Magnon change".
#[cfg(any(feature = "ssr", test))]
#[must_use]
pub fn scope_sentence(keys: &[String]) -> String {
    let names: Vec<String> = keys.iter().map(|k| scope_badge_text(k)).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Where a token stands today.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TokenStatus {
    /// Still works.
    Active,
    /// Past its expiry.
    Expired,
    /// Revoked by hand.
    Revoked,
}

/// One personal token in the table. Never carries the secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonalTokenView {
    /// Token id, for Revoke.
    pub id: String,
    /// Where it's used, for example "Laptop CLI".
    pub label: String,
    /// Scope keys it carries.
    pub scopes: Vec<String>,
    /// Day it was made, for example "Oct 27, 2026".
    pub created_on: String,
    /// Day it stops working.
    pub expires_on: String,
    /// Day it was last used, or `None` when it never was.
    pub last_used_on: Option<String>,
    /// Active, expired or revoked.
    pub status: TokenStatus,
}

/// A token just made: the only time its secret is sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatedTokenView {
    /// Where it's used.
    pub label: String,
    /// The secret, shown once.
    pub secret: RevealOnce,
    /// Scope keys it carries.
    pub scopes: Vec<String>,
    /// Day it stops working.
    pub expires_on: String,
}

/// How dates read on the token and device pages, for example "Oct 27, 2026".
#[cfg(feature = "ssr")]
pub fn display_day(at: &chrono::DateTime<chrono::Utc>) -> String {
    at.format("%b %-d, %Y").to_string()
}

#[cfg(feature = "ssr")]
pub mod ssr {
    use lepton_identity::tokens::{ApiScope, TokenLifetime};
    use leptos::prelude::ServerFnError;

    /// Parse ticked scope keys; an unknown shape fails like Lepton's own scope check.
    pub fn parse_scopes(keys: &[String]) -> Result<Vec<ApiScope>, ServerFnError> {
        keys.iter()
            .map(|k| {
                ApiScope::parse(k)
                    .map_err(|_| ServerFnError::new("reason_class=scopes: unknown scope"))
            })
            .collect()
    }

    /// 30 or 90 days; anything else is refused.
    pub fn lifetime(days: u32) -> Result<TokenLifetime, ServerFnError> {
        match days {
            30 => Ok(TokenLifetime::Days30),
            90 => Ok(TokenLifetime::Days90),
            _ => Err(ServerFnError::new(
                "reason_class=profile: lifetime must be 30 or 90 days",
            )),
        }
    }

    /// The scope keys stored on a token row.
    pub fn scope_keys(json: Option<&serde_json::Value>) -> Vec<String> {
        lepton_identity::tokens::scopes_from_json(json)
            .iter()
            .map(|s| s.as_str().to_string())
            .collect()
    }

    /// Check a fresh authenticator code and open the confirmation window Lepton's token,
    /// device and move calls require. Each of those asks for its own code.
    pub async fn confirm_code(totp_code: &str) -> Result<(), ServerFnError> {
        use lepton_auth::step_up::{verify_totp_for_session, StepUpScope};

        verify_totp_for_session(StepUpScope::SensitiveMutation, totp_code)
            .await
            .map(|_| ())
            .map_err(|e| e.to_server_fn_error())
    }

    pub fn row_id(rid: Option<&valence::RecordId>) -> String {
        rid.map_or_else(String::new, |rid| {
            valence::extract_id_from_record(rid).unwrap_or_else(|_| rid.id().to_string())
        })
    }
}

/// The APIs a token can call on this site, in the host's order. Empty when the host
/// registered none, and then no token can be made.
#[uf_product_macros::server]
pub async fn api_scopes() -> Result<Vec<ScopeOption>, ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        lepton_auth::require_auth_user().await?;
        Ok(lepton_auth::scopes::registered_scopes()
            .iter()
            .map(|info| ScopeOption {
                key: info.scope.as_str().to_string(),
                label: info.label.clone(),
            })
            .collect())
    }
    #[cfg(not(feature = "ssr"))]
    {
        Err(ServerFnError::new("server only"))
    }
}

/// The viewer's personal tokens, newest first, including expired and revoked ones.
#[uf_product_macros::server]
pub async fn list_personal_tokens() -> Result<Vec<PersonalTokenView>, ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        let (v, _) = crate::service_users::server::ssr::session().await?;
        let rows = lepton_auth::tokens::list_personal_tokens(&v)
            .await
            .map_err(|e| ServerFnError::new(e.to_string()))?;
        let now = chrono::Utc::now();
        let mut out: Vec<(chrono::DateTime<chrono::Utc>, PersonalTokenView)> = rows
            .iter()
            .map(|row| {
                let status = if row.revoked_at().is_some() {
                    TokenStatus::Revoked
                } else if *row.expires_at() <= now {
                    TokenStatus::Expired
                } else {
                    TokenStatus::Active
                };
                (
                    *row.created_at(),
                    PersonalTokenView {
                        id: ssr::row_id(row.id()),
                        label: row.label().clone(),
                        scopes: ssr::scope_keys(Some(row.scopes())),
                        created_on: display_day(row.created_at()),
                        expires_on: display_day(row.expires_at()),
                        last_used_on: row.last_used_at().map(display_day),
                        status,
                    },
                )
            })
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.0));
        Ok(out.into_iter().map(|(_, view)| view).collect())
    }
    #[cfg(not(feature = "ssr"))]
    {
        Err(ServerFnError::new("server only"))
    }
}

/// Make a personal token. Needs a fresh authenticator code. The response is the only time
/// the secret is sent.
#[uf_product_macros::server(step_up = "fresh")]
pub async fn create_personal_token(
    /// Where it will be used, 1 to 80 characters.
    label: String,
    /// Scope keys it may call.
    scopes: Vec<String>,
    /// 30 or 90.
    days: u32,
    /// Fresh authenticator code confirming it.
    totp_code: String,
) -> Result<CreatedTokenView, ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        use lepton_auth::tokens::NewPersonalToken;

        ssr::confirm_code(&totp_code).await?;
        let (v, _) = crate::service_users::server::ssr::session().await?;
        let parsed = ssr::parse_scopes(&scopes)?;
        let created = lepton_auth::tokens::create_personal_token(
            &v,
            NewPersonalToken {
                label: &label,
                scopes: &parsed,
                lifetime: ssr::lifetime(days)?,
            },
        )
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
        tracing::info!(
            target: "lepton_app.tokens",
            scope_count = parsed.len(),
            lifetime_days = days,
            "personal token created"
        );
        Ok(CreatedTokenView {
            label: created.row.label().clone(),
            secret: RevealOnce::new(created.token),
            scopes: ssr::scope_keys(Some(created.row.scopes())),
            expires_on: display_day(created.row.expires_at()),
        })
    }
    #[cfg(not(feature = "ssr"))]
    {
        let _ = (label, scopes, days, totp_code);
        Err(ServerFnError::new("server only"))
    }
}

/// Revoke one of the viewer's personal tokens so it stops working now.
#[uf_product_macros::server]
pub async fn revoke_personal_token(
    /// Token id.
    token_id: String,
) -> Result<(), ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        let (v, _) = crate::service_users::server::ssr::session().await?;
        lepton_auth::tokens::revoke_personal_token(&v, &token_id)
            .await
            .map_err(|e| ServerFnError::new(e.to_string()))?;
        tracing::info!(target: "lepton_app.tokens", "personal token revoked");
        Ok(())
    }
    #[cfg(not(feature = "ssr"))]
    {
        let _ = token_id;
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

/// Explain a token server error without showing server text.
#[must_use]
pub fn token_error(raw: &str) -> &'static str {
    if raw.contains("totp_enrollment_required") {
        return "Set up an authenticator in Account Settings before this action.";
    }
    if raw.contains("STEP_UP:") {
        return "Confirm it's you with your authenticator code, then try again.";
    }
    match reason_class(raw) {
        "session" | "actor" => "Sign in again to manage tokens.",
        "step_up" => "Confirm it's you with your authenticator code, then try again.",
        "profile" => "Give the token a label of up to 80 characters.",
        "scopes" => "Tick at least one API it can call.",
        "not_configured" => "Tokens aren't available on this site yet.",
        "quota" => "You have the most tokens allowed. Revoke one first.",
        "not_found" => "That token is already gone. Reload to see the current list.",
        "forbidden" => "You can't change this token.",
        "suspended" | "paused" => "This service user is paused. Resume it to give it tokens.",
        _ => "Something went wrong. Nothing was changed. Try again.",
    }
}

/// "APIs it can call": one checkbox per registered scope, with a hint under them and the
/// "Tick at least one" error once the person has unticked everything.
#[component]
pub fn ScopeFields(
    /// The host's scopes, each with its ticked signal.
    options: Vec<(ScopeOption, RwSignal<bool>)>,
    /// Line under the checkboxes.
    hint: String,
    /// Prefix for each checkbox's test id: `{test_prefix}-{key}`.
    test_prefix: &'static str,
) -> impl IntoView {
    let ticks: Vec<RwSignal<bool>> = options.iter().map(|(_, on)| *on).collect();
    // The error waits until someone changes a box, so an untouched form isn't scolded.
    let touched = RwSignal::new(false);
    let watched = ticks.clone();
    Effect::new(move |seen: Option<()>| {
        for t in &watched {
            t.track();
        }
        if seen.is_some() {
            touched.set(true);
        }
    });
    let none_ticked = Signal::derive(move || touched.get() && !ticks.iter().any(|t| t.get()));
    let rows = options
        .into_iter()
        .map(|(scope, on)| {
            let test_id = format!("{test_prefix}-{}", scope.key);
            view! {
                <div data-testid=test_id>
                    <Checkbox checked=on label=scope.label size=Signal::from(CheckboxSize::Medium) />
                </div>
            }
        })
        .collect_view();
    view! {
        <Field label="APIs it can call">
            <Flex vertical=true gap=FlexGap::Small>
                {rows}
                <Caption2>{hint}</Caption2>
                <Show when=move || none_ticked.get()>
                    <div data-testid=format!("{test_prefix}-none") role="alert">
                        <MessageBar intent=MessageBarIntent::Error>"Tick at least one API it can call."</MessageBar>
                    </div>
                </Show>
            </Flex>
        </Field>
    }
}

/// Pair each scope with a ticked signal, ticking those in `preselected`.
#[must_use]
pub fn scope_signals(
    options: Vec<ScopeOption>,
    preselected: &[String],
) -> Vec<(ScopeOption, RwSignal<bool>)> {
    options
        .into_iter()
        .map(|o| {
            let on = preselected.contains(&o.key);
            (o, RwSignal::new(on))
        })
        .collect()
}

/// The ticked keys, in the host's order.
pub fn ticked(options: &[(ScopeOption, RwSignal<bool>)]) -> Vec<String> {
    options
        .iter()
        .filter(|(_, on)| on.get())
        .map(|(o, _)| o.key.clone())
        .collect()
}

/// A read-only scope badge.
#[component]
pub fn ScopeBadge(
    /// Scope key.
    key: String,
) -> impl IntoView {
    view! {
        <span data-testid="token-scope-badge">
            <Badge appearance=BadgeAppearance::Outline size=BadgeSize::Small color=BadgeColor::Informative>
                {scope_badge_text(&key)}
            </Badge>
        </span>
    }
}

/// Badges for a list of scope keys.
#[component]
pub fn ScopeBadges(
    /// Scope keys.
    keys: Vec<String>,
) -> impl IntoView {
    view! {
        <Flex gap=FlexGap::Small wrap=FlexWrap::Wrap>
            {keys.into_iter().map(|key| view! { <ScopeBadge key=key /> }).collect_view()}
        </Flex>
    }
}

/// "30 days" or "90 days".
#[component]
pub fn LifetimeChoice(
    /// Selected value, `"30"` or `"90"`.
    value: RwSignal<Option<String>>,
    /// Field label.
    label: &'static str,
    /// Test id on the wrapper.
    test_id: &'static str,
    /// Optional line under the choice.
    #[prop(optional)]
    hint: Option<&'static str>,
) -> impl IntoView {
    view! {
        <div data-testid=test_id>
            <Field label=label>
                <Flex vertical=true gap=FlexGap::Small>
                    <RadioGroup bind=RadioGroupBind::from(value) layout=RadioGroupLayout::Horizontal>
                        <Radio value="30".to_string() label="30 days".to_string() />
                        <Radio value="90".to_string() label="90 days".to_string() />
                    </RadioGroup>
                    {hint.map(|h| view! { <Caption2>{h}</Caption2> })}
                </Flex>
            </Field>
        </div>
    }
}

/// Days from the lifetime choice; 30 unless 90 is picked.
#[must_use]
pub fn lifetime_days(value: Option<&str>) -> u32 {
    if value == Some("90") {
        90
    } else {
        30
    }
}

fn create_request() -> lepton_auth_ui::StepUpRequest {
    lepton_auth_ui::StepUpRequest {
        title: "Confirm it's you".to_string(),
        description: Some(
            "Enter the code from your authenticator app to make a personal token.".to_string(),
        ),
        action: None,
        policy: lepton_auth_ui::StepUpPolicy::Totp,
    }
}

/// `/user/tokens` page.
///
/// Wrap in [`uf_product::routes::RequireAuthenticated`] at the route.
#[component]
pub fn YourTokensPage() -> impl IntoView {
    let scopes = Resource::new(|| (), |()| api_scopes());
    let tokens = Resource::new(|| (), |()| list_personal_tokens());
    // The reveal sits above the list's Suspense, so reloading the list keeps it.
    let created = RwSignal::new(None::<CreatedTokenView>);
    let reload = Callback::new(move |()| tokens.refetch());
    view! {
        <ContentContainer max_width="1100px".to_string() data_testid="your-tokens-page".to_string()>
            <Flex vertical=true gap=FlexGap::Large>
                <Flex vertical=true gap=FlexGap::Small>
                    <Title3>"Your tokens"</Title3>
                    <Caption1>"A personal token lets a tool or an agent act as you, through the APIs you tick. Treat it like a password. For a device others can use, sign it in as one of your service users instead."</Caption1>
                </Flex>
                {move || match created.get() {
                    Some(token) => view! {
                        <PersonalReveal token=token on_done=Callback::new(move |()| created.set(None)) />
                    }.into_any(),
                    None => view! {
                        <Card>
                            <CardHeader><Subtitle2>"New personal token"</Subtitle2></CardHeader>
                            <Suspense fallback=|| view! {
                                <CardContent><Skeleton><SkeletonItem size=Signal::from(SkeletonItemSize::S48) /></Skeleton></CardContent>
                            }>
                                {move || scopes.get().map(|res| match res {
                                    Ok(list) => view! {
                                        <NewTokenForm scopes=list on_created=Callback::new(move |t| {
                                            created.set(Some(t));
                                            reload.run(());
                                        }) />
                                    }.into_any(),
                                    Err(e) => view! {
                                        <CardContent>
                                            <div data-testid="your-tokens-form-error">
                                                <MessageBar intent=MessageBarIntent::Error>{token_error(&e.to_string())}</MessageBar>
                                            </div>
                                        </CardContent>
                                    }.into_any(),
                                })}
                            </Suspense>
                        </Card>
                    }.into_any(),
                }}
                <Transition fallback=|| view! { <TokensLoading /> }>
                    {move || tokens.get().map(|res| match res {
                        Ok(list) if list.is_empty() => view! {
                            <div data-testid="your-tokens-empty">
                                <Card>
                                    <EmptyState
                                        icon=icondata::AiLockOutlined
                                        message="No personal tokens yet"
                                        description="Create one above to use the CLI or an agent as you."
                                    />
                                </Card>
                            </div>
                        }.into_any(),
                        Ok(list) => view! { <TokensTable tokens=list on_changed=reload /> }.into_any(),
                        Err(e) => view! {
                            <div data-testid="your-tokens-error">
                                <MessageBar intent=MessageBarIntent::Error>{token_error(&e.to_string())}</MessageBar>
                            </div>
                        }.into_any(),
                    })}
                </Transition>
                <Caption1>"Your service users' tokens are on each service user's page, under Service users."</Caption1>
            </Flex>
        </ContentContainer>
    }
}

#[component]
fn TokensLoading() -> impl IntoView {
    view! {
        <div data-testid="your-tokens-loading">
            <Card>
                <CardContent>
                    <Skeleton>
                        <SkeletonItem size=Signal::from(SkeletonItemSize::S16) />
                        <SkeletonItem size=Signal::from(SkeletonItemSize::S16) />
                        <SkeletonItem size=Signal::from(SkeletonItemSize::S16) />
                    </Skeleton>
                </CardContent>
            </Card>
        </div>
    }
}

#[component]
fn NewTokenForm(scopes: Vec<ScopeOption>, on_created: Callback<CreatedTokenView>) -> impl IntoView {
    let label = RwSignal::new(String::new());
    let ttl = RwSignal::new(Some("30".to_string()));
    let error = RwSignal::new(None::<String>);
    let picked = scope_signals(scopes, &[]);
    let stored = StoredValue::new(picked.clone());
    let can_submit = Signal::derive(move || {
        !label.with(|l| l.trim().is_empty()) && stored.with_value(|p| !ticked(p).is_empty())
    });
    let submit = move |_| {
        error.set(None);
        let l = label.get_untracked();
        let keys = stored.with_value(|p| {
            p.iter()
                .filter(|(_, on)| on.get_untracked())
                .map(|(o, _)| o.key.clone())
                .collect::<Vec<_>>()
        });
        let days = lifetime_days(ttl.get_untracked().as_deref());
        // The step-up dialog collects a fresh code; on success the reveal replaces the form.
        spawn_with_fresh_code_as(create_request(), error, on_created, move |code| {
            let (l, keys) = (l.clone(), keys.clone());
            async move { create_personal_token(l, keys, days, code).await }
        });
    };
    view! {
        <CardContent>
            <Flex vertical=true gap=FlexGap::Medium>
                <div data-testid="your-tokens-label">
                    <Field label="Label" required=true>
                        <Input
                            bind=InputBind { name: "label".into(), ..InputBind::new(label) }
                            appearance=InputAppearance::with_placeholder("Laptop CLI")
                        />
                    </Field>
                </div>
                <ScopeFields
                    options=picked
                    hint="It acts as you, so it can do what you can, but only through these APIs.".to_string()
                    test_prefix="your-tokens-scope"
                />
                <LifetimeChoice value=ttl label="Expires" test_id="your-tokens-ttl" />
                {move || error.get().map(|e| view! {
                    <div data-testid="your-tokens-create-error">
                        <MessageBar intent=MessageBarIntent::Error>{token_error(&e)}</MessageBar>
                    </div>
                })}
            </Flex>
        </CardContent>
        <CardFooter>
            <div data-testid="your-tokens-create">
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

#[component]
fn PersonalReveal(token: CreatedTokenView, on_done: Callback<()>) -> impl IntoView {
    let secret = token.secret.expose().to_string();
    let title = format!("Token for you: {}", token.label);
    view! {
        <div data-testid="your-tokens-reveal">
            <Card elevation=MaterialElevation::Raised>
                <CardHeader><Subtitle2>{title}</Subtitle2></CardHeader>
                <CardContent>
                    <Flex vertical=true gap=FlexGap::Medium>
                        <MessageBar intent=MessageBarIntent::Warning>
                            "Copy this token now. You won't see it again."
                        </MessageBar>
                        <Flex vertical=true gap=FlexGap::Small>
                            <div data-testid="your-tokens-secret"><Code text=secret.clone() /></div>
                            <Flex justify=FlexJustify::End>
                                <CopyButton text=secret label="Copy token" test_id="your-tokens-copy" />
                            </Flex>
                        </Flex>
                        <Caption1>"Give it to the CLI with: uf login --token <profile>"</Caption1>
                        <Flex gap=FlexGap::Small wrap=FlexWrap::Wrap>
                            <Badge appearance=BadgeAppearance::Tint size=BadgeSize::Small color=BadgeColor::Important>
                                "Personal · acts as you"
                            </Badge>
                            <ScopeBadges keys=token.scopes />
                        </Flex>
                    </Flex>
                </CardContent>
                <CardFooter>
                    <div data-testid="your-tokens-done">
                        <Button appearance=ButtonAppearance::Primary on_click=Callback::new(move |_| on_done.run(()))>
                            "Done"
                        </Button>
                    </div>
                </CardFooter>
            </Card>
        </div>
    }
}

fn status_badge(status: TokenStatus) -> AnyView {
    let (color, text) = match status {
        TokenStatus::Active => (BadgeColor::Success, "Active"),
        TokenStatus::Expired => (BadgeColor::Subtle, "Expired"),
        TokenStatus::Revoked => (BadgeColor::Subtle, "Revoked"),
    };
    view! {
        <Badge appearance=BadgeAppearance::Tint size=BadgeSize::Small color=color>{text}</Badge>
    }
    .into_any()
}

/// One personal token on a phone: label, APIs, dates, status and Revoke.
#[component]
fn TokenListRow(
    token: PersonalTokenView,
    revoking: RwSignal<Option<PersonalTokenView>>,
) -> impl IntoView {
    let dates = format!(
        "Created {} · Expires {} · Last used {}",
        token.created_on,
        token.expires_on,
        token.last_used_on.clone().unwrap_or_else(|| "never".into())
    );
    let active = token.status == TokenStatus::Active;
    let revoke_id = format!("your-tokens-revoke-{}", token.label);
    let (label, scopes, status) = (token.label.clone(), token.scopes.clone(), token.status);
    view! {
        <div data-testid="your-tokens-row">
            <Flex justify=FlexJustify::SpaceBetween align=FlexAlign::Center gap=FlexGap::Small wrap=FlexWrap::Wrap>
                <Flex vertical=true gap=FlexGap::Small>
                    <Body1>{label}</Body1>
                    <ScopeBadges keys=scopes />
                    <Caption1>{dates}</Caption1>
                    {status_badge(status)}
                </Flex>
                {active.then(|| view! {
                    <div data-testid=revoke_id>
                        <Button size=ButtonSize::Small on_click=Callback::new(move |_| revoking.set(Some(token.clone())))>
                            "Revoke"
                        </Button>
                    </div>
                })}
            </Flex>
        </div>
    }
}

#[component]
fn TokensTable(tokens: Vec<PersonalTokenView>, on_changed: Callback<()>) -> impl IntoView {
    use orbital_data::{DataRecord, DataValue};
    use orbital_datatable::{
        DataTable, DataTableColumnDef, DataTableRowModel, DataTableSource, DataTableToolbarConfig,
        PagingMode,
    };

    let narrow = use_breakpoint_down(Breakpoint::Md);
    let by_id = StoredValue::new(tokens.clone());
    let rows = RwSignal::new(
        tokens
            .iter()
            .map(|t| {
                let text = |v: String| DataValue::Text(v);
                DataTableRowModel::new(DataRecord::new(
                    t.id.clone(),
                    std::collections::HashMap::from([
                        ("token".to_string(), text(t.label.clone())),
                        ("created".to_string(), text(t.created_on.clone())),
                        ("expires".to_string(), text(t.expires_on.clone())),
                        (
                            "last_used".to_string(),
                            text(t.last_used_on.clone().unwrap_or_else(|| "Never".into())),
                        ),
                        ("status".to_string(), text(format!("{:?}", t.status))),
                        ("actions".to_string(), text(String::new())),
                    ]),
                ))
            })
            .collect::<Vec<_>>(),
    );
    let revoking = RwSignal::new(None::<PersonalTokenView>);
    let error = RwSignal::new(None::<String>);
    let find = move |id: &str| by_id.with_value(|all| all.iter().find(|t| t.id == id).cloned());

    let columns = move || {
        let token_view = Arc::new(move |record: DataRecord| {
            let t = find(&record.id);
            let (label, scopes) = t.map(|t| (t.label, t.scopes)).unwrap_or_default();
            view! {
                <Flex vertical=true gap=FlexGap::Small>
                    <Body1>{label}</Body1>
                    <ScopeBadges keys=scopes />
                </Flex>
            }
            .into_any()
        });
        let status_view = Arc::new(move |record: DataRecord| {
            find(&record.id).map_or_else(|| ().into_any(), |t| status_badge(t.status))
        });
        let actions_view = Arc::new(move |record: DataRecord| {
            let Some(t) = find(&record.id) else {
                return ().into_any();
            };
            if t.status != TokenStatus::Active {
                return ().into_any();
            }
            let test_id = format!("your-tokens-revoke-{}", t.label);
            view! {
                <div data-testid=test_id>
                    <Button size=ButtonSize::Small on_click=Callback::new(move |_| revoking.set(Some(t.clone())))>
                        "Revoke"
                    </Button>
                </div>
            }
            .into_any()
        });
        vec![
            DataTableColumnDef::new("token", "Token").with_cell_view(token_view),
            DataTableColumnDef::new("created", "Created"),
            DataTableColumnDef::new("expires", "Expires"),
            DataTableColumnDef::new("last_used", "Last used"),
            DataTableColumnDef::new("status", "Status").with_cell_view(status_view),
            DataTableColumnDef::new("actions", "Actions").with_cell_view(actions_view),
        ]
    };

    let open = RwSignal::new(false);
    Effect::new(move |_| open.set(revoking.with(Option::is_some)));
    Effect::new(move |_| {
        if !open.get() && revoking.with_untracked(Option::is_some) {
            revoking.set(None);
        }
    });
    let confirm = move |_| {
        let Some(t) = revoking.get_untracked() else {
            return;
        };
        revoking.set(None);
        error.set(None);
        spawn_local_scoped(async move {
            match revoke_personal_token(t.id).await {
                Ok(()) => on_changed.run(()),
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    view! {
        {move || error.get().map(|e| view! {
            <div data-testid="your-tokens-revoke-error">
                <MessageBar intent=MessageBarIntent::Error>{token_error(&e)}</MessageBar>
            </div>
        })}
        <div data-testid="your-tokens-table">
            {move || if narrow.get() {
                // Below md the table's list view shows fields as text only, with no Revoke
                // button, so phones get a card list instead.
                let list = by_id.get_value();
                view! {
                    <Card>
                        <CardContent>
                            <Flex vertical=true gap=FlexGap::Medium>
                                {list.into_iter().map(|t| view! { <TokenListRow token=t revoking=revoking /> }).collect_view()}
                            </Flex>
                        </CardContent>
                    </Card>
                }.into_any()
            } else {
                view! {
                    <DataTable
                        data_source=DataTableSource::Client(rows)
                        paging=PagingMode::None
                        toolbar_config=DataTableToolbarConfig {
                            quick_search: false,
                            filter_panel: false,
                            column_picker: false,
                            pivot: false,
                            export_menu: false,
                        }
                        columns=columns()
                        sortable=false
                        auto_row_height=true
                    />
                }.into_any()
            }}
        </div>
        <Dialog open=open>
            <DialogSurface>
                <DialogBody>
                    <DialogTitle>{move || revoking.get().map(|t| format!("Revoke “{}”?", t.label)).unwrap_or_default()}</DialogTitle>
                    <DialogContent>
                        <div data-testid="your-tokens-revoke-confirm">
                            <Body1>"It stops working straight away. Anything using it has to get a new token."</Body1>
                        </div>
                    </DialogContent>
                    <DialogActions>
                        <Button appearance=ButtonAppearance::Secondary on_click=Callback::new(move |_| revoking.set(None))>
                            "Cancel"
                        </Button>
                        <div data-testid="your-tokens-revoke-submit">
                            <Button appearance=ButtonAppearance::Primary on_click=Callback::new(confirm)>
                                "Revoke"
                            </Button>
                        </div>
                    </DialogActions>
                </DialogBody>
            </DialogSurface>
        </Dialog>
    }
}

/// Lazy `/user/tokens` page.
#[derive(Clone, Copy, Debug, Default)]
pub struct YourTokensRoute;

#[lazy_route]
impl LazyRoute for YourTokensRoute {
    fn data() -> Self {
        Self
    }

    fn view(_this: Self) -> AnyView {
        view! {
            <uf_product::routes::RequireAuthenticated>
                <YourTokensPage />
            </uf_product::routes::RequireAuthenticated>
        }
        .into_any()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_badge_text_reads_like_the_mock() {
        assert_eq!(scope_badge_text("magnon:read"), "Magnon read");
        assert_eq!(scope_badge_text("magnon:write"), "Magnon change");
        assert_eq!(scope_badge_text("files:read"), "Files read");
        assert_eq!(scope_badge_text("spectra"), "Spectra");
    }

    #[test]
    fn scope_sentence_joins() {
        assert_eq!(scope_sentence(&[]), "");
        assert_eq!(scope_sentence(&["magnon:read".into()]), "Magnon read");
        assert_eq!(
            scope_sentence(&[
                "magnon:read".into(),
                "magnon:write".into(),
                "files:read".into()
            ]),
            "Magnon read, Magnon change and Files read"
        );
    }

    #[test]
    fn token_error_maps_reason_classes() {
        let cases = [
            ("reason_class=profile: label", "label"),
            ("reason_class=scopes", "Tick at least one"),
            ("reason_class=not_configured", "aren't available"),
            ("reason_class=quota: limit 25", "most tokens"),
            ("reason_class=not_found", "already gone"),
            ("reason_class=step_up: step_up_required", "authenticator"),
            ("STEP_UP:step_up_required: window", "authenticator"),
            (
                "STEP_UP:totp_enrollment_required",
                "Set up an authenticator",
            ),
            ("reason_class=paused", "paused"),
        ];
        for (raw, expected) in cases {
            assert!(token_error(raw).contains(expected), "{raw}");
        }
        assert!(token_error("db exploded at /var/x.sqlite").starts_with("Something went wrong"));
    }

    #[test]
    fn lifetime_days_defaults_to_30() {
        assert_eq!(lifetime_days(Some("90")), 90);
        assert_eq!(lifetime_days(Some("30")), 30);
        assert_eq!(lifetime_days(None), 30);
    }
}
