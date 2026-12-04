//! [`PersonPicker`]: one typeahead for people, teams and service users.

use std::cell::RefCell;
use std::time::Duration;

use leptos::prelude::*;
use orbital_core_components::{ChipSelector, ChipSelectorMode, ChipSelectorVariant};
use orbital_primitives::{Field, Flex, FlexGap};
use uf_product::components::Caption1;

use super::listing::{build_listing, Listing, ListingInput};
use super::rows::{chip_groups, picked_options};
use super::server::search_people;
use super::types::{is_searchable, PickedPrincipal, PickerGroup, PrincipalKind};

/// Rows a search asks for per kind.
const SEARCH_LIMIT: u32 = 20;
/// Wait after the last keystroke before searching.
const DEBOUNCE: Duration = Duration::from_millis(200);
/// Recent picks kept for the empty box.
const MAX_RECENTS: usize = 5;
/// Rows remembered from earlier listings, so a pick still resolves after the list moved on.
const MAX_SHOWN: usize = 200;

thread_local! {
    // Browser-only memory of this page's picks. The server never writes it, so one
    // person's picks can't reach another person's render.
    static RECENTS: RefCell<Vec<PickedPrincipal>> = const { RefCell::new(Vec::new()) };
}

fn recent_picks() -> Vec<PickedPrincipal> {
    RECENTS.with_borrow(Clone::clone)
}

fn remember(pick: &PickedPrincipal) {
    if cfg!(feature = "ssr") || matches!(pick.kind, PrincipalKind::Extra(_)) {
        return;
    }
    RECENTS.with_borrow_mut(|recents| {
        recents.retain(|p| p.key() != pick.key());
        recents.insert(0, pick.clone());
        recents.truncate(MAX_RECENTS);
    });
}

/// The message a failed search shows.
fn search_error_text(error: &ServerFnError) -> String {
    match error {
        ServerFnError::ServerError(msg) => msg.clone(),
        _ => "Search isn't working right now. Try again.".to_string(),
    }
}

/// The kinds a picker searches, in group order.
fn searched_kinds(people: bool, teams: bool, service_users: bool) -> Vec<PrincipalKind> {
    [
        (people, PrincipalKind::User),
        (teams, PrincipalKind::Team),
        (service_users, PrincipalKind::ServiceUser),
    ]
    .into_iter()
    .filter_map(|(on, kind)| on.then_some(kind))
    .collect()
}

/// The option keys of `picks`, in order.
fn keys_of(picks: &[PickedPrincipal]) -> Vec<String> {
    picks.iter().map(PickedPrincipal::key).collect()
}

/// The value for the selector's `keys`: current picks keep their data, new keys resolve
/// against the rows the list has offered, and a key neither knows is dropped.
fn resolve_keys(
    keys: &[String],
    current: &[PickedPrincipal],
    shown: &[PickedPrincipal],
) -> Vec<PickedPrincipal> {
    keys.iter()
        .filter_map(|key| {
            current
                .iter()
                .chain(shown)
                .find(|p| p.key() == *key)
                .cloned()
        })
        .collect()
}

/// Server answers for the query, keyed by the query they answer.
type Answers = RwSignal<Option<(String, Vec<PickedPrincipal>)>>;

/// Searches 200 ms after `query` stops changing, once it has two characters and `kinds`
/// isn't empty. Stale answers are dropped.
fn debounced_search(
    query: RwSignal<String>,
    kinds: StoredValue<Vec<PrincipalKind>>,
) -> (Answers, RwSignal<Option<String>>) {
    let results: Answers = RwSignal::new(None);
    let search_error = RwSignal::new(None::<String>);
    let generation = StoredValue::new(0_u64);
    Effect::new(move |_| {
        let q = query.get();
        generation.update_value(|g| *g += 1);
        let current = generation.get_value();
        search_error.set(None);
        // No searched kind means nothing to ask the server; the listing shows only the
        // caller's groups.
        if !is_searchable(&q) || kinds.with_value(Vec::is_empty) {
            results.set(None);
            return;
        }
        let q = q.trim().to_string();
        // The timer fires outside any owner; run the search under the picker's, so it
        // stops with the picker.
        let owner = Owner::current();
        set_timeout(
            move || {
                if generation.try_get_value() != Some(current) {
                    return;
                }
                let Some(owner) = owner else {
                    return;
                };
                owner.with(|| {
                    leptos::task::spawn_local_scoped(async move {
                        let outcome =
                            search_people(q.clone(), kinds.get_value(), SEARCH_LIMIT).await;
                        if generation.try_get_value() != Some(current) {
                            return;
                        }
                        let (rows, error) = match outcome {
                            Ok(rows) => (rows, None),
                            Err(e) => (Vec::new(), Some(search_error_text(&e))),
                        };
                        results.try_set(Some((q, rows)));
                        search_error.try_set(error);
                    })
                });
            },
            DEBOUNCE,
        );
    });
    (results, search_error)
}

/// Adds the listing's pickable rows to `shown`, keeping the newest [`MAX_SHOWN`].
fn remember_shown(shown: &mut Vec<PickedPrincipal>, listing: &Listing) {
    for p in listing.pickable() {
        if !shown.iter().any(|r| r.key() == p.key()) {
            shown.push(p.clone());
        }
    }
    let overflow = shown.len().saturating_sub(MAX_SHOWN);
    shown.drain(..overflow);
}

/// One typeahead for people, teams and service users.
///
/// Built on Orbital's `ChipSelector` in its Persona variant, so picks sit inside the
/// input. `single` makes it a Persona selector: the one pick shows as a Persona (avatar,
/// name, second line) and the next pick replaces it. Otherwise each pick is a chip with
/// an avatar and a remove button. Backspace in an empty box removes the last pick. The open list shows the current picks
/// first, then the caller's `extra_groups`, then Recent on a short query or People, Teams
/// and Service users once the server answered. Rows are Personas with a name and a
/// secondary line (a short id, a team size, "Service user · owned by …"), never an email.
///
/// The server search starts after two characters, 200 ms after the last keystroke; an
/// empty box lists only this page's recent picks and the caller's `extra_groups`, never
/// the directory. A line at the top of the open list says when it is short and why
/// ("Type 2 or more letters to search.", "Searching…", "No one matches."). Up and Down
/// move, Enter picks, Esc closes.
///
/// ```rust,ignore
/// use lepton_shell::people::{PersonPicker, PickedPrincipal};
/// use leptos::prelude::*;
///
/// let owners = RwSignal::new(Vec::<PickedPrincipal>::new());
/// view! { <PersonPicker value=owners teams=true label="Owners" /> };
/// ```
// The props are the picker's public API: one flag per searchable kind and per mode.
#[allow(clippy::fn_params_excessive_bools)]
#[component]
pub fn PersonPicker(
    /// Picked principals. Single mode holds at most one.
    value: RwSignal<Vec<PickedPrincipal>>,
    /// A new pick replaces the old one instead of adding a chip.
    #[prop(default = false)]
    single: bool,
    /// Search people (`lepton_people`).
    #[prop(default = true)]
    people: bool,
    /// Search teams (`polaron_team`).
    #[prop(default = false)]
    teams: bool,
    /// Search service users (`lepton_service_users`).
    #[prop(default = false)]
    service_users: bool,
    /// Rows shown disabled, such as existing members.
    #[prop(optional, into)]
    exclude: Signal<Vec<PickedPrincipal>>,
    /// Caller-supplied groups shown above People. With `people`, `teams` and
    /// `service_users` all off, these are the only rows and the server is never asked.
    #[prop(optional, into)]
    extra_groups: Signal<Vec<PickerGroup>>,
    /// Typed text. Pass your own signal to load `extra_groups` for what's typed, such as
    /// a search over a list too long to send whole. The picker writes it as the person
    /// types and clears it after a pick; a picked caller row that drops out of the groups
    /// keeps its chip.
    #[prop(optional)]
    query: Option<RwSignal<String>>,
    /// Input placeholder.
    #[prop(optional, into)]
    placeholder: MaybeProp<String>,
    /// Field label.
    #[prop(optional, into)]
    label: MaybeProp<String>,
    /// Shows the picks read-only, with no input and no remove buttons.
    #[prop(optional, into)]
    disabled: Signal<bool>,
    /// Called with the new value after each pick or removal.
    #[prop(optional)]
    on_change: Option<Callback<Vec<PickedPrincipal>>>,
    /// Name each group's search source in its header, and say which searched groups found
    /// nothing. Caller groups use their `caption` and `empty_text` when they set them.
    #[prop(default = false)]
    show_sources: bool,
    /// End each row and chip with a Person, Team or Service user badge. Caller rows get
    /// one when their option sets `kind`.
    #[prop(default = false)]
    kind_badges: bool,
) -> impl IntoView {
    let kinds = StoredValue::new(searched_kinds(people, teams, service_users));
    let query = query.unwrap_or_else(|| RwSignal::new(String::new()));
    let recent = RwSignal::new(Vec::<PickedPrincipal>::new());
    // Rows the list has offered, so a picked key resolves after the list moved on.
    let shown = StoredValue::new(Vec::<PickedPrincipal>::new());
    // The selector's keys, kept in step with `value` both ways.
    let keys = RwSignal::new(value.with_untracked(|v| keys_of(v)));
    let (results, search_error) = debounced_search(query, kinds);
    Effect::new(move |_| recent.set(recent_picks()));

    let listing = Signal::derive(move || {
        let q = query.get();
        let answered = results.get();
        let answered = answered.as_ref().filter(|(asked, _)| asked == q.trim());
        let (extra, exclude, picked, recents) =
            (extra_groups.get(), exclude.get(), value.get(), recent.get());
        kinds.with_value(|kinds| {
            build_listing(&ListingInput {
                extra: &extra,
                kinds,
                query: &q,
                results: answered.map(|(_, rows)| rows.as_slice()),
                recents: &recents,
                picked: &picked,
                exclude: &exclude,
                show_sources,
                kind_badges,
            })
        })
    });
    let groups = Signal::derive(move || {
        let listing = listing.get();
        shown.update_value(|rows| remember_shown(rows, &listing));
        chip_groups(&listing)
    });
    let picked = Signal::derive(move || value.with(|v| picked_options(v, kind_badges)));
    let status = MaybeProp::derive(move || listing.with(|l| l.status.map(str::to_string)));

    let commit = move |next: Vec<PickedPrincipal>| {
        value.set(next.clone());
        if let Some(cb) = on_change {
            cb.run(next);
        }
    };
    // A pick, a removal or Backspace in the selector: resolve its keys into the value.
    Effect::new(move |_| {
        let keys_now = keys.get();
        let current = value.get_untracked();
        if keys_of(&current) == keys_now {
            return;
        }
        let next = shown.with_value(|rows| resolve_keys(&keys_now, &current, rows));
        if next == current {
            keys.set(keys_of(&current));
            return;
        }
        for pick in next.iter().filter(|p| !current.contains(p)) {
            remember(pick);
        }
        recent.set(recent_picks());
        commit(next);
    });
    // The caller changed the value: show it in the selector.
    Effect::new(move |_| {
        let next = value.with(|v| keys_of(v));
        if keys.with_untracked(|k| *k != next) {
            keys.set(next);
        }
    });

    let placeholder = Signal::derive(move || {
        placeholder
            .get()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| "Search by name".to_string())
    });
    let aria_label = MaybeProp::derive(move || label.get().or_else(|| Some(placeholder.get())));
    let mode = if single {
        ChipSelectorMode::Single
    } else {
        ChipSelectorMode::Multiple
    };
    let on_search = Callback::new(move |text: String| query.set(text));

    view! {
        <Flex vertical=true full_width=true attr:data-testid="person-picker">
            <Field label=label>
                <Flex vertical=true gap=FlexGap::Small full_width=true>
                    // The server already matched the rows, on more than the name (a
                    // team's id, say), so the selector shows every row it is given.
                    <ChipSelector
                        bind=keys
                        options=picked
                        groups=groups
                        mode=mode
                        variant=ChipSelectorVariant::Persona
                        placeholder=placeholder
                        empty_placeholder=placeholder
                        aria_label=aria_label
                        on_search=on_search
                        disabled=disabled
                        disable_filter=true
                        status=status
                    />
                    {move || search_error.get().map(|msg| view! {
                        <span data-testid="person-picker-error" role="alert">
                            <Caption1>{msg}</Caption1>
                        </span>
                    })}
                </Flex>
            </Field>
        </Flex>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::people::listing::fixtures::*;
    use crate::people::types::{kind_badge, source_caption};
    use orbital_primitives::BadgeColor;

    #[test]
    fn source_caption_per_kind_happy() {
        assert_eq!(
            source_caption(&PrincipalKind::User),
            Some("People · Lepton users")
        );
        assert_eq!(
            source_caption(&PrincipalKind::Team),
            Some("Teams · Polaron teams you belong to")
        );
        assert_eq!(
            source_caption(&PrincipalKind::ServiceUser),
            Some("Service users · Lepton service users")
        );
        let results = [noor(), atlas()];
        let listing = build_listing(&ListingInput {
            show_sources: true,
            ..input("no", Some(&results))
        });
        assert_eq!(
            labels(&listing),
            [
                "People · Lepton users",
                "Teams · Polaron teams you belong to"
            ]
        );
    }

    #[test]
    fn kind_badge_label_per_kind_happy() {
        assert_eq!(
            badge(&PrincipalKind::User),
            Some(("Person", BadgeColor::Subtle.as_str()))
        );
        assert_eq!(
            badge(&PrincipalKind::Team),
            Some(("Team", BadgeColor::Informative.as_str()))
        );
        assert_eq!(
            badge(&PrincipalKind::ServiceUser),
            Some(("Service user", BadgeColor::Subtle.as_str()))
        );
        let results = [noor(), atlas()];
        let listing = build_listing(&ListingInput {
            kind_badges: true,
            ..input("no", Some(&results))
        });
        let badges: Vec<_> = listing
            .groups
            .iter()
            .flat_map(|g| &g.rows)
            .map(|r| r.badge.map(|(text, _)| text))
            .collect();
        assert_eq!(badges, [Some("Person"), Some("Team")]);
    }

    #[test]
    fn extra_group_rows_have_no_badge_sad() {
        let extra = [extra_group()];
        let results = [noor()];
        let listing = build_listing(&ListingInput {
            extra: &extra,
            kind_badges: true,
            ..input("au", Some(&results))
        });
        assert_eq!(labels(&listing), ["From this event", "People"]);
        let extra_row = &listing.groups[0].rows[0];
        assert_eq!(extra_row.principal.key(), "extra:author");
        assert!(extra_row.badge.is_none());
        assert!(kind_badge(&PrincipalKind::Extra("x".into())).is_none());
        assert!(listing.groups[1].rows[0].badge.is_some());
    }

    #[test]
    fn server_error_text_keeps_server_message_happy() {
        let e = ServerFnError::new("Sign in to search people.");
        assert_eq!(search_error_text(&e), "Sign in to search people.");
    }

    #[test]
    fn server_error_text_hides_transport_detail_sad() {
        let e: ServerFnError = ServerFnError::Request("connection reset".into());
        assert_eq!(
            search_error_text(&e),
            "Search isn't working right now. Try again."
        );
    }

    #[test]
    fn picked_key_resolves_against_offered_rows_happy() {
        let keys = [atlas().key()];
        assert_eq!(resolve_keys(&keys, &[noor()], &[atlas()]), vec![atlas()]);
        let both = [noor().key(), atlas().key()];
        assert_eq!(
            resolve_keys(&both, &[noor()], &[atlas()]),
            vec![noor(), atlas()]
        );
    }

    #[test]
    fn unknown_key_is_dropped_sad() {
        let keys = [noor().key(), "user:nobody".to_string()];
        assert_eq!(resolve_keys(&keys, &[noor()], &[]), vec![noor()]);
        assert_eq!(keys_of(&[noor(), atlas()]), ["user:u1", "team:t1"]);
    }

    #[test]
    fn searched_kinds_follow_flags_happy() {
        assert_eq!(
            searched_kinds(true, false, true),
            vec![PrincipalKind::User, PrincipalKind::ServiceUser]
        );
    }

    #[test]
    fn searched_kinds_all_off_searches_nothing_sad() {
        assert_eq!(searched_kinds(false, false, false), vec![]);
    }
}
