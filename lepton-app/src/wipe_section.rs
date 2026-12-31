//! Danger Zone card: wipe legal account via [`lepton_auth::actions::account::WipeAccount`].

use lepton_auth::account_api::WIPE_CONFIRM_PHRASE;
use lepton_auth::actions::account::WipeAccount;
use lepton_auth::actions::totp::get_totp_settings_status;
use leptos::prelude::*;
use uf_product::components::{Body1, Caption1, Card, CardContent, CardHeader, Subtitle2};
use uf_product::primitives::*;

/// Account wipe form (Owner): password, type-to-confirm, and an authenticator code when
/// the account has one enrolled.
#[component]
pub fn AccountWipeSection() -> impl IntoView {
    let wipe_action = ServerAction::<WipeAccount>::new();
    let totp = Resource::new(|| (), |()| async move { get_totp_settings_status().await });
    // Shown unless we know there's no authenticator, so a failed status load can't lock
    // anyone out of deleting their account.
    let needs_code = Signal::derive(move || !matches!(totp.get(), Some(Ok(s)) if !s.totp_enabled));
    // An authenticator enrolled on this page after it loaded: a failed delete reloads the
    // status so the code field appears for the next try.
    Effect::new(move |_| {
        if matches!(wipe_action.value().get(), Some(Err(_))) {
            totp.refetch();
        }
    });

    view! {
        <Card>
            <CardHeader>
                <Subtitle2>"Delete account"</Subtitle2>
            </CardHeader>
            <CardContent>
                <Flex vertical=true gap=FlexGap::Medium>
                    <div data-testid="account-wipe-section">
                        <Body1>
                            "This permanently deletes your account, emails, personas, and sign-in data. It cannot be undone."
                        </Body1>
                    </div>
                    <Caption1>
                        "Type " {WIPE_CONFIRM_PHRASE} " to confirm and enter your current password."
                        {move || needs_code.get().then_some(" Enter a code from your authenticator app too.")}
                    </Caption1>
                    <Show when=move || matches!(wipe_action.value().get(), Some(Err(_)))>
                        <div data-testid="account-wipe-error">
                            <MessageBar intent=MessageBarIntent::Error>
                                {move || {
                                    wipe_action
                                        .value()
                                        .get()
                                        .and_then(Result::err)
                                        .map_or_else(
                                            || "Unable to delete the account right now.".to_string(),
                                            |e| e.to_string(),
                                        )
                                }}
                            </MessageBar>
                        </div>
                    </Show>
                    <ActionForm action=wipe_action>
                        <div data-testid="account-wipe-form">
                            <Flex vertical=true gap=FlexGap::Medium>
                                <Field label="Type DELETE to confirm" required=true>
                                    <Input
                                        bind=InputBind {
                                            name: "confirm_phrase".into(),
                                            ..InputBind::default()
                                        }
                                        appearance=InputAppearance {
                                            input_type: Signal::from(InputType::Text),
                                            ..Default::default()
                                        }
                                    />
                                </Field>
                                <Field label="Current password" required=true>
                                    <Input
                                        bind=InputBind {
                                            name: "current_password".into(),
                                            ..InputBind::default()
                                        }
                                        appearance=InputAppearance {
                                            input_type: Signal::from(InputType::Password),
                                            ..Default::default()
                                        }
                                    />
                                </Field>
                                // WipeAccount always takes `totp_code`; it's empty when no authenticator is enrolled.
                                <Show
                                    when=move || needs_code.get()
                                    fallback=|| view! { <input type="hidden" name="totp_code" value="" /> }
                                >
                                    <Field label="Authenticator code">
                                        <Input
                                            bind=InputBind {
                                                name: "totp_code".into(),
                                                ..InputBind::default()
                                            }
                                            appearance=InputAppearance {
                                                input_type: Signal::from(InputType::Text),
                                                ..Default::default()
                                            }
                                        />
                                    </Field>
                                </Show>
                                <Flex gap=FlexGap::Small justify=FlexJustify::End>
                                    <Button
                                        button_type=ButtonType::Submit
                                        appearance=ButtonAppearance::Danger
                                        disabled=wipe_action.pending()
                                        attr:data-testid="account-wipe-submit"
                                    >
                                        {move || {
                                            if wipe_action.pending().get() {
                                                "Deleting…"
                                            } else {
                                                "Delete account"
                                            }
                                        }}
                                    </Button>
                                </Flex>
                            </Flex>
                        </div>
                    </ActionForm>
                </Flex>
            </CardContent>
        </Card>
    }
}
