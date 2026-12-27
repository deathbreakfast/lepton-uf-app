use crate::profile_photo_display::ProfilePhotoDisplay;
use crate::profile_photo_upload::ProfilePhotoUpload;
use leptos::prelude::*;
use leptos_router::hooks::use_navigate;
use serde::{Deserialize, Serialize};
use uf_product::components::{Caption1, Card, CardContent, ContentContainer, Subtitle2, Title3};
use uf_product::primitives::*;
use uf_product::{use_auth_context, use_auth_state};

/// Payload for [`get_my_profile`]: display name, Valence profile id, and optional photo file id.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileData {
    /// User-facing display name (editable via [`update_my_profile`]).
    pub display_name: String,
    /// Valence `UserProfile` record id (string form).
    pub profile_id: String,
    /// Meson File id when an active photo exists (fed to `<MesonImg>`).
    pub photo_file_id: Option<String>,
    /// Optional contact email (owner-only unless shared).
    pub contact_email: Option<String>,
    /// Who can read `contact_email`: [`SHARE_OWNER`] or [`SHARE_SIGNED_IN`].
    pub contact_email_share: String,
    /// Optional contact phone (owner-only unless shared).
    pub contact_phone: Option<String>,
    /// Who can read `contact_phone`: [`SHARE_OWNER`] or [`SHARE_SIGNED_IN`].
    pub contact_phone_share: String,
    /// Optional chat handle (owner-only unless shared).
    pub chat_handle: Option<String>,
    /// Who can read `chat_handle`: [`SHARE_OWNER`] or [`SHARE_SIGNED_IN`].
    pub chat_handle_share: String,
}

/// Share setting value: only the profile owner reads the field (the default).
pub const SHARE_OWNER: &str = "owner";
/// Share setting value: any signed-in user reads the field.
pub const SHARE_SIGNED_IN: &str = "signed_in";

/// Max chat handle length (aligned with lepton-identity `chat_handle` MaxLength(64)).
pub const MAX_CHAT_HANDLE_CHARS: usize = 64;

/// Validate and normalize one optional contact value.
///
/// An empty or whitespace-only value means "remove this field" and returns `Ok(None)`.
///
/// # Errors
///
/// Returns the plain message to show next to the field when the trimmed value is
/// not acceptable.
pub fn validate_contact_email(value: &str) -> Result<Option<String>, &'static str> {
    const MSG: &str = "Enter an email address like name@example.com.";
    let v = value.trim();
    if v.is_empty() {
        return Ok(None);
    }
    let ok = v.chars().count() <= 254
        && !v.chars().any(char::is_whitespace)
        && v.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && !domain.contains('@')
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
        });
    if ok {
        Ok(Some(v.to_string()))
    } else {
        Err(MSG)
    }
}

/// Validate a contact phone number and normalize it to E.164 (`+15550100162`).
///
/// Spaces, dashes, dots and parentheses are dropped. The number must start with `+` and
/// the country code, with 7 to 15 digits in all. Returns `Ok(None)` for an empty value.
///
/// # Errors
///
/// Returns the plain message to show next to the field when the number is malformed.
pub fn validate_contact_phone(value: &str) -> Result<Option<String>, &'static str> {
    const MSG: &str =
        "Enter a phone number with 7 to 15 digits, starting with + and the country code.";
    let v = value.trim();
    if v.is_empty() {
        return Ok(None);
    }
    let Some(rest) = v.strip_prefix('+') else {
        return Err(MSG);
    };
    let mut digits = String::new();
    for c in rest.chars() {
        match c {
            '0'..='9' => digits.push(c),
            ' ' | '-' | '(' | ')' | '.' => {}
            _ => return Err(MSG),
        }
    }
    if (7..=15).contains(&digits.len()) && !digits.starts_with('0') {
        Ok(Some(format!("+{digits}")))
    } else {
        Err(MSG)
    }
}

/// Validate a chat handle (at most [`MAX_CHAT_HANDLE_CHARS`] characters).
///
/// Returns the trimmed value, or `Ok(None)` for an empty value.
///
/// # Errors
///
/// Returns the plain message to show next to the field when the handle is too long.
pub fn validate_chat_handle(value: &str) -> Result<Option<String>, &'static str> {
    let v = value.trim();
    if v.is_empty() {
        return Ok(None);
    }
    if v.chars().count() > MAX_CHAT_HANDLE_CHARS {
        return Err("Keep the chat handle to 64 characters.");
    }
    Ok(Some(v.to_string()))
}

/// Max display name length (aligned with lepton-identity `UserProfile` MaxLength(255)).
pub const MAX_DISPLAY_NAME_CHARS: usize = 255;

/// Validate a display name before Valence update (empty / over-long).
///
/// Returns the trimmed name on success.
///
/// # Errors
///
/// Returns `Err` with a stable message when:
///
/// - the trimmed name is empty (`"Display name cannot be empty"`);
/// - the trimmed name exceeds [`MAX_DISPLAY_NAME_CHARS`] (`"Display name is too long"`).
pub fn validate_display_name(display_name: &str) -> Result<&str, &'static str> {
    let trimmed = display_name.trim();
    if trimmed.is_empty() {
        return Err("Display name cannot be empty");
    }
    if trimmed.chars().count() > MAX_DISPLAY_NAME_CHARS {
        return Err("Display name is too long");
    }
    Ok(trimmed)
}

/// Browser-facing profile server-fn error (lepton `reason_class=` style).
///
/// Drops Valence/backend detail so MessageBars never echo internal errors.
#[cfg(any(feature = "ssr", test))]
fn profile_server_err(reason_class: &'static str, message: &'static str) -> ServerFnError {
    ServerFnError::new(format!("reason_class={reason_class}: {message}"))
}

/// Load (or lazily create) the signed-in user's [`ProfileData`].
///
/// # Errors
///
/// Returns [`ServerFnError`] when auth is missing, Valence query/create fails,
/// profile construction fails, or the persisted row has no id. Messages use
/// opaque `reason_class=` strings suitable for UI MessageBars.
#[server(GetMyProfile)]
pub async fn get_my_profile() -> Result<ProfileData, ServerFnError> {
    use chrono::Utc;
    use lepton_auth::{require_auth_user, user_valence};
    use lepton_identity::generated::UserProfile;
    use valence::{Model, RecordPredicate};

    let (ctx, user) = require_auth_user().await?;
    let user_thing = user.id.clone();
    let user_email = user.email.clone();
    let v = user_valence(&ctx)?;

    let existing = UserProfile::query(&v, valence::use_!(r"On your **account profile** page we **load your display name, contact details and profile photo reference** so you can view and edit them. If you have never opened this page, we **create a profile** from your account email first. The photo file itself is fetched through the files API when a photo is set."))
        .where_user(RecordPredicate::Equals(user_thing.clone()))
        .first()
        .await
        .map_err(|_| profile_server_err("profile_query", "failed to load profile"))?;

    let profile = match existing {
        Some(p) => p,
        None => {
            let new_profile = UserProfile::new(
                user_thing,
                user_email.clone(),
                user_email,
                Utc::now(),
                Utc::now(),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
            )
            .map_err(|_| profile_server_err("profile_build", "failed to build profile"))?;

            UserProfile::create(new_profile, &v, valence::use_!(r"On your **account profile** page, if you have never opened it before, we **create a profile** from your account email so you can set a **display name** and photo. You use this on the profile page."))
                .await
                .map_err(|_| profile_server_err("profile_create", "failed to create profile"))?
        }
    };

    let profile_id = profile
        .id()
        .map(|t| t.id().to_string())
        .ok_or_else(|| profile_server_err("profile_id", "profile id missing"))?;

    let photo_file_id = profile.active_photo().map(|rid| rid.id().to_string());

    use lepton_identity::generated::{
        UserProfileChatHandleShare, UserProfileContactEmailShare, UserProfileContactPhoneShare,
    };
    let share = |signed_in: bool| {
        if signed_in {
            SHARE_SIGNED_IN
        } else {
            SHARE_OWNER
        }
        .to_string()
    };

    Ok(ProfileData {
        display_name: profile.display_name().to_string(),
        profile_id,
        photo_file_id,
        contact_email: profile.contact_email().map(ToString::to_string),
        contact_email_share: share(matches!(
            profile.contact_email_share(),
            Some(UserProfileContactEmailShare::SignedIn)
        )),
        contact_phone: profile.contact_phone().map(ToString::to_string),
        contact_phone_share: share(matches!(
            profile.contact_phone_share(),
            Some(UserProfileContactPhoneShare::SignedIn)
        )),
        chat_handle: profile.chat_handle().map(ToString::to_string),
        chat_handle_share: share(matches!(
            profile.chat_handle_share(),
            Some(UserProfileChatHandleShare::SignedIn)
        )),
    })
}

/// Persist a new display name for the signed-in user's profile.
///
/// # Errors
///
/// - [`ServerFnError::Args`] when `display_name` is empty/whitespace.
/// - [`ServerFnError`] when auth is missing, the profile row is absent, validation
///   fails, or the Valence commit fails. Non-args failures use opaque
///   `reason_class=` messages (no Valence detail).
#[server(UpdateMyProfile)]
pub async fn update_my_profile(display_name: String) -> Result<(), ServerFnError> {
    use lepton_auth::{require_auth_user, user_valence};
    use lepton_identity::generated::UserProfile;
    use valence::RecordPredicate;

    let display_name = match validate_display_name(&display_name) {
        Ok(name) => name.to_string(),
        Err(msg) => return Err(ServerFnError::Args(msg.into())),
    };

    let (ctx, user) = require_auth_user().await?;
    let user_thing = user.id.clone();
    let v = user_valence(&ctx)?;

    let profile = UserProfile::query(&v, valence::use_!(r"On your **account profile** page we **load your display name, contact details and profile photo reference** so you can view and edit them. If you have never opened this page, we **create a profile** from your account email first. The photo file itself is fetched through the files API when a photo is set."))
        .where_user(RecordPredicate::Equals(user_thing))
        .first()
        .await
        .map_err(|_| profile_server_err("profile_query", "failed to load profile"))?
        .ok_or_else(|| profile_server_err("profile_missing", "profile not found"))?;

    profile
        .get_mutable(&v, valence::use_!(r"When you save on **account profile**, we **update your display name** on your profile record so the page shows what you just entered. Only you use this change on your profile; it is not published as a directory listing to other people from this save alone."))
        .set_display_name(display_name)
        .map_err(|_| profile_server_err("profile_validate", "display name rejected"))?
        .commit()
        .await
        .map_err(|_| profile_server_err("profile_update", "failed to update profile"))?;

    Ok(())
}

/// Persist the signed-in user's contact fields and who can see each one.
///
/// An empty value removes that field and its share setting. A share value other than
/// [`SHARE_SIGNED_IN`] means owner-only.
///
/// # Errors
///
/// - [`ServerFnError::Args`] with the field's plain message when a value fails validation.
/// - [`ServerFnError`] when auth is missing, the profile row is absent, or the Valence
///   commit fails (opaque `reason_class=` messages).
#[server(UpdateMyContact)]
pub async fn update_my_contact(
    contact_email: String,
    contact_email_share: String,
    contact_phone: String,
    contact_phone_share: String,
    chat_handle: String,
    chat_handle_share: String,
) -> Result<(), ServerFnError> {
    use lepton_auth::{require_auth_user, user_valence};
    use lepton_identity::generated::{
        UserProfile, UserProfileChatHandleShare, UserProfileContactEmailShare,
        UserProfileContactPhoneShare,
    };
    use valence::RecordPredicate;

    let args = |m: &'static str| -> ServerFnError { ServerFnError::Args(m.into()) };
    let email = validate_contact_email(&contact_email).map_err(args)?;
    let phone = validate_contact_phone(&contact_phone).map_err(args)?;
    let chat = validate_chat_handle(&chat_handle).map_err(args)?;
    let signed_in = |s: &str| s == SHARE_SIGNED_IN;

    let (ctx, user) = require_auth_user().await?;
    let user_thing = user.id.clone();
    let v = user_valence(&ctx)?;

    let profile = UserProfile::query(&v, valence::use_!(r"On your **account profile** page we **load your display name, contact details and profile photo reference** so you can view and edit them. If you have never opened this page, we **create a profile** from your account email first. The photo file itself is fetched through the files API when a photo is set."))
        .where_user(RecordPredicate::Equals(user_thing))
        .first()
        .await
        .map_err(|_| profile_server_err("profile_query", "failed to load profile"))?
        .ok_or_else(|| profile_server_err("profile_missing", "profile not found"))?;

    let rejected = |_| profile_server_err("profile_validate", "contact details rejected");
    let mut m = profile.get_mutable(&v, valence::use_!(r"When you save **contact details** on **account profile**, we **update your contact email, phone and chat handle** and who can see each one. Each value stays visible only to you unless you choose to share it with signed-in people."));
    m = match email {
        Some(e) => m
            .set_contact_email(e)
            .map_err(rejected)?
            .set_contact_email_share(if signed_in(&contact_email_share) {
                UserProfileContactEmailShare::SignedIn
            } else {
                UserProfileContactEmailShare::Owner
            })
            .map_err(rejected)?,
        None => m.clear_contact_email().clear_contact_email_share(),
    };
    m = match phone {
        Some(p) => m
            .set_contact_phone(p)
            .map_err(rejected)?
            .set_contact_phone_share(if signed_in(&contact_phone_share) {
                UserProfileContactPhoneShare::SignedIn
            } else {
                UserProfileContactPhoneShare::Owner
            })
            .map_err(rejected)?,
        None => m.clear_contact_phone().clear_contact_phone_share(),
    };
    m = match chat {
        Some(c) => m
            .set_chat_handle(c)
            .map_err(rejected)?
            .set_chat_handle_share(if signed_in(&chat_handle_share) {
                UserProfileChatHandleShare::SignedIn
            } else {
                UserProfileChatHandleShare::Owner
            })
            .map_err(rejected)?,
        None => m.clear_chat_handle().clear_chat_handle_share(),
    };
    m.commit()
        .await
        .map_err(|_| profile_server_err("profile_update", "failed to update contact details"))?;

    Ok(())
}

/// Text for a failed contact save: the field's plain message, or a generic one.
fn contact_error_text(e: &ServerFnError) -> String {
    match e {
        ServerFnError::Args(m) | ServerFnError::ServerError(m) if !m.contains("reason_class=") => {
            m.clone()
        }
        _ => "Couldn't save your contact details. Try again.".to_string(),
    }
}

/// `/user/profile` page: display name and profile photo editing.
#[component]
pub fn ProfilePage() -> impl IntoView {
    let auth_state = use_auth_state();
    let navigate = use_navigate();
    let auth = use_auth_context();

    Effect::new(move |_| {
        if !auth_state.with(|s| s.is_authenticated()) {
            navigate(lepton_auth::paths::SIGNIN, Default::default());
        }
    });

    let profile_resource = Resource::new(|| (), |_| get_my_profile());

    let update_action = ServerAction::<UpdateMyProfile>::new();

    Effect::new(move |_| {
        if update_action.value().get() == Some(Ok(())) {
            profile_resource.refetch();
            auth.trigger_refresh();
        }
    });

    let contact_action = ServerAction::<UpdateMyContact>::new();

    Effect::new(move |_| {
        if contact_action.value().get() == Some(Ok(())) {
            profile_resource.refetch();
        }
    });

    let on_photo_uploaded = Callback::new(move |()| {
        profile_resource.refetch();
    });

    view! {
        <ContentContainer max_width="600px" data_testid="profile-container">
            <Flex vertical=true gap=FlexGap::Large>
                <Title3>"Edit Profile"</Title3>
                {move || match update_action.value().get() {
                    Some(Ok(())) => view! {
                        <div data-testid="profile-success">
                            <MessageBar intent=MessageBarIntent::Success>
                                "Profile updated successfully."
                            </MessageBar>
                        </div>
                    }.into_any(),
                    Some(Err(e)) => view! {
                        <div data-testid="profile-error">
                            <MessageBar intent=MessageBarIntent::Error>
                                {e.to_string()}
                            </MessageBar>
                        </div>
                    }.into_any(),
                    None => ().into_any(),
                }}
                <Suspense fallback=move || view! { <Spinner /> }>
                    {move || {
                        profile_resource.get().map(|result| {
                            match result {
                                Ok(profile) => {
                                    let display_name = profile.display_name.clone();
                                    let profile_id = profile.profile_id.clone();
                                    let photo_file_id = profile.photo_file_id.clone();
                                    let display_name_signal = Signal::derive({
                                        let dn = display_name.clone();
                                        move || dn.clone()
                                    });
                                    let photo_file_id_prop = MaybeProp::from(photo_file_id);
                                    let profile_id_signal = Signal::derive({
                                        let pid = profile_id.clone();
                                        move || pid.clone()
                                    });

                                    let contact_fields = [
                                        ("email", "Email", "name@example.com", "contact_email", profile.contact_email.clone(), profile.contact_email_share.clone()),
                                        ("phone", "Phone", "(555) 010-0100", "contact_phone", profile.contact_phone.clone(), profile.contact_phone_share.clone()),
                                        ("chat", "Chat handle", "@name on your team's chat", "chat_handle", profile.chat_handle.clone(), profile.chat_handle_share.clone()),
                                    ]
                                    .into_iter()
                                    .map(|(key, label, placeholder, name, value, share)| {
                                        let share_name = format!("{name}_share");
                                        let current = value.clone().unwrap_or_default();
                                        let badge = value.map(|_| {
                                            let signed_in = share == SHARE_SIGNED_IN;
                                            view! {
                                                <div data-testid=format!("profile-contact-{key}-badge")>
                                                    <Badge
                                                        appearance=BadgeAppearance::Tint
                                                        size=BadgeSize::Small
                                                        color=if signed_in { BadgeColor::Informative } else { BadgeColor::Subtle }
                                                    >
                                                        {if signed_in { "Signed-in people" } else { "Only me" }}
                                                    </Badge>
                                                </div>
                                            }
                                        });
                                        let mut input_bind = InputBind::new(current);
                                        input_bind.name = name.into();
                                        let mut select_bind = SelectBind::new(share);
                                        select_bind.name = share_name.into();
                                        view! {
                                            <Flex vertical=true gap=FlexGap::Small>
                                                <div data-testid=format!("profile-contact-{key}")>
                                                    <Field label=label>
                                                        <Input
                                                            bind=input_bind
                                                            appearance=InputAppearance::with_placeholder(placeholder)
                                                        />
                                                    </Field>
                                                </div>
                                                <div data-testid=format!("profile-contact-{key}-share")>
                                                    <Field label="Who can see it">
                                                        <Select bind=select_bind>
                                                            <option value=SHARE_OWNER>"Only me"</option>
                                                            <option value=SHARE_SIGNED_IN>"Signed-in people"</option>
                                                        </Select>
                                                    </Field>
                                                </div>
                                                {badge}
                                            </Flex>
                                        }
                                    })
                                    .collect_view();

                                    view! {
                                        <Flex vertical=true gap=FlexGap::Large>
                                            <Card>
                                                <CardContent>
                                                <div data-testid="profile-photo-section">
                                                <Flex
                                                    vertical=true
                                                    align=FlexAlign::Center
                                                    gap=FlexGap::Medium
                                                >
                                                    <Subtitle2>"Profile photo"</Subtitle2>
                                                    <ProfilePhotoDisplay
                                                        photo_file_id=photo_file_id_prop
                                                        display_name=display_name_signal
                                                    />
                                                    <ProfilePhotoUpload
                                                        profile_id=profile_id_signal
                                                        on_upload=on_photo_uploaded
                                                    />
                                                </Flex>
                                                </div>
                                                </CardContent>
                                            </Card>

                                            <ActionForm action=update_action>
                                                <Card>
                                                    <CardContent>
                                                    <Flex vertical=true gap=FlexGap::Medium>
                                                        <Subtitle2>"Display name"</Subtitle2>
                                                        <div data-testid="profile-display-name">
                                                            <Field label="Display Name" required=true>
                                                                <Input
                                                                    bind={
                                                                        let mut bind = InputBind::new(display_name);
                                                                        bind.name = "display_name".into();
                                                                        bind
                                                                    }
                                                                    appearance=InputAppearance::with_placeholder("Enter your display name")
                                                                />
                                                            </Field>
                                                        </div>
                                                        <div data-testid="profile-submit">
                                                            <Flex gap=FlexGap::Small>
                                                                <Button button_type=ButtonType::Submit appearance=ButtonAppearance::Primary>
                                                                    "Save"
                                                                </Button>
                                                            </Flex>
                                                        </div>
                                                    </Flex>
                                                    </CardContent>
                                                </Card>
                                            </ActionForm>

                                            <ActionForm action=contact_action>
                                                <div data-testid="profile-contact">
                                                <Card>
                                                    <CardContent>
                                                    <Flex vertical=true gap=FlexGap::Medium>
                                                        <Subtitle2>"Contact"</Subtitle2>
                                                        <Caption1>
                                                            "Add a way for people to reach you. Each one stays private until you share it. Signed-in people means anyone signed in to this site, on any product page that shows your profile."
                                                        </Caption1>
                                                        {move || match contact_action.value().get() {
                                                            Some(Ok(())) => view! {
                                                                <div data-testid="profile-contact-success">
                                                                    <MessageBar intent=MessageBarIntent::Success>
                                                                        "Contact details saved."
                                                                    </MessageBar>
                                                                </div>
                                                            }.into_any(),
                                                            Some(Err(e)) => view! {
                                                                <div data-testid="profile-contact-error">
                                                                    <MessageBar intent=MessageBarIntent::Error>
                                                                        {contact_error_text(&e)}
                                                                    </MessageBar>
                                                                </div>
                                                            }.into_any(),
                                                            None => ().into_any(),
                                                        }}
                                                        {contact_fields}
                                                        <Caption1>
                                                            "These stay on your account until you remove them, and they're erased when you delete your account."
                                                        </Caption1>
                                                        <div data-testid="profile-contact-save">
                                                            <Flex gap=FlexGap::Small>
                                                                <Button button_type=ButtonType::Submit appearance=ButtonAppearance::Primary>
                                                                    "Save contact details"
                                                                </Button>
                                                            </Flex>
                                                        </div>
                                                    </Flex>
                                                    </CardContent>
                                                </Card>
                                                </div>
                                            </ActionForm>
                                        </Flex>
                                    }.into_any()
                                }
                                Err(e) => {
                                    view! {
                                        <MessageBar intent=MessageBarIntent::Error>
                                            {format!("Failed to load profile: {e}")}
                                        </MessageBar>
                                    }.into_any()
                                }
                            }
                        })
                    }}
                </Suspense>
            </Flex>
        </ContentContainer>
    }
}

#[cfg(test)]
mod tests {
    use super::{
        profile_server_err, validate_chat_handle, validate_contact_email, validate_contact_phone,
        validate_display_name, MAX_DISPLAY_NAME_CHARS,
    };

    #[test]
    fn contact_email_accepts_and_trims_happy() {
        assert_eq!(
            validate_contact_email("  a@b.example "),
            Ok(Some("a@b.example".into()))
        );
        assert_eq!(validate_contact_email("  "), Ok(None));
    }

    #[test]
    fn contact_email_rejects_malformed_sad() {
        for bad in ["nope", "a@b", "@b.example", "a@@b.example", "a b@c.example"] {
            assert!(validate_contact_email(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn contact_phone_accepts_formats_happy() {
        assert_eq!(
            validate_contact_phone("+1 (555) 010-0162"),
            Ok(Some("+15550100162".into()))
        );
        assert_eq!(validate_contact_phone(""), Ok(None));
    }

    #[test]
    fn contact_phone_rejects_bad_sad() {
        for bad in [
            "12345",
            "+1234567890123456",
            "+555-abc-0162",
            "5550100162",
            "+0155501001",
        ] {
            assert!(validate_contact_phone(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn chat_handle_limits_length() {
        assert_eq!(validate_chat_handle(" @a "), Ok(Some("@a".into())));
        assert_eq!(validate_chat_handle(""), Ok(None));
        assert!(validate_chat_handle(&"a".repeat(65)).is_err());
        assert!(validate_chat_handle(&"a".repeat(64)).is_ok());
    }

    #[test]
    fn validate_display_name_accepts_trimmed_happy() {
        assert_eq!(validate_display_name("  Ada  "), Ok("Ada"));
    }

    #[test]
    fn validate_display_name_rejects_empty_sad() {
        assert_eq!(
            validate_display_name("   "),
            Err("Display name cannot be empty")
        );
    }

    #[test]
    fn validate_display_name_rejects_overlong_sad() {
        let long: String = "a".repeat(MAX_DISPLAY_NAME_CHARS + 1);
        assert_eq!(
            validate_display_name(&long),
            Err("Display name is too long")
        );
    }

    #[test]
    fn validate_display_name_accepts_exact_max_happy() {
        let exact: String = "a".repeat(MAX_DISPLAY_NAME_CHARS);
        assert_eq!(validate_display_name(&exact), Ok(exact.as_str()));
    }

    #[test]
    fn profile_server_err_is_opaque_reason_class_happy() {
        let err = profile_server_err("profile_query", "failed to load profile");
        let msg = err.to_string();
        assert!(msg.contains("reason_class=profile_query"));
        assert!(msg.contains("failed to load profile"));
        assert!(
            !msg.contains("valence"),
            "must not embed backend crate names"
        );
    }
}
