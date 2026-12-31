//! What the picker hands Orbital's `ChipSelector`: Persona options and titled groups
//! built from a [`Listing`].

use orbital_core_components::{ChipOption, ChipOptionGroup};
use orbital_primitives::BadgeColor;

use super::listing::Listing;
use super::types::{kind_badge, PickedPrincipal};

/// One Persona option for `principal`: its name, second line and photo, an optional kind
/// badge, and disabled when it can't be picked.
pub fn chip_option(
    principal: &PickedPrincipal,
    badge: Option<(&'static str, BadgeColor)>,
    disabled: bool,
) -> ChipOption {
    let mut option = ChipOption::new(principal.key(), principal.label.clone());
    if let Some(line) = &principal.secondary {
        option = option.secondary(line.clone());
    }
    if let Some(src) = &principal.image_url {
        option = option.avatar_src(src.clone());
    }
    if let Some((text, color)) = badge {
        option = option.badge(text, color);
    }
    if disabled {
        option = option.disabled();
    }
    option
}

/// The current picks as options, so their chips have names and the open list shows them
/// first, marked selected.
pub fn picked_options(picked: &[PickedPrincipal], kind_badges: bool) -> Vec<ChipOption> {
    picked
        .iter()
        .map(|p| {
            let badge = if kind_badges {
                kind_badge(&p.kind)
            } else {
                None
            };
            chip_option(p, badge, false)
        })
        .collect()
}

/// The listing's groups as titled sections. A group with no rows keeps its place only
/// when it has text to show instead (a searched source that found nothing, with
/// `show_sources` on).
pub fn chip_groups(listing: &Listing) -> Vec<ChipOptionGroup> {
    listing
        .groups
        .iter()
        .filter(|g| !g.rows.is_empty() || g.empty_text.is_some())
        .map(|g| {
            let options = g
                .rows
                .iter()
                .map(|r| chip_option(&r.principal, r.badge, r.disabled))
                .collect();
            let group = ChipOptionGroup::new(g.label.clone(), options);
            match &g.empty_text {
                Some(text) if g.rows.is_empty() => group.empty_text(text.clone()),
                _ => group,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::people::listing::fixtures::*;
    use crate::people::listing::{build_listing, ListingInput};

    #[test]
    fn option_carries_key_name_second_line_and_photo_happy() {
        let mut noor = noor();
        noor.secondary = Some("u1a2b3".into());
        noor.image_url = Some("/api/files/f1".into());
        let option = chip_option(&noor, None, false);
        assert_eq!(option.value, "user:u1");
        assert_eq!(option.text, "Noor Haddad");
        assert_eq!(option.secondary.as_deref(), Some("u1a2b3"));
        assert_eq!(option.avatar_src.as_deref(), Some("/api/files/f1"));
        assert!(!option.disabled);
    }

    #[test]
    fn option_without_photo_or_second_line_sad() {
        let option = chip_option(&atlas(), None, true);
        assert!(option.secondary.is_none());
        assert!(option.avatar_src.is_none());
        assert!(option.disabled);
    }

    #[test]
    fn groups_carry_badges_and_disabled_rows_happy() {
        let results = [noor(), atlas()];
        let exclude = [noor()];
        let listing = build_listing(&ListingInput {
            exclude: &exclude,
            kind_badges: true,
            ..input("no", Some(&results))
        });
        let groups = chip_groups(&listing);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].header, "People");
        assert!(groups[0].options[0].disabled);
        assert_eq!(
            groups[0].options[0].badge.as_ref().map(|b| b.text.as_str()),
            Some("Person")
        );
        assert!(!groups[1].options[0].disabled);
    }

    #[test]
    fn empty_searched_group_keeps_its_text_with_sources_happy() {
        let results = [noor()];
        let listing = build_listing(&ListingInput {
            show_sources: true,
            ..input("no", Some(&results))
        });
        let groups = chip_groups(&listing);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[1].header, "Teams · Polaron teams you belong to");
        assert!(groups[1].options.is_empty());
        assert_eq!(groups[1].empty_text.as_deref(), Some("No teams match."));
        assert!(groups[0].empty_text.is_none());
    }

    #[test]
    fn empty_group_without_sources_is_left_out_sad() {
        let results = [noor()];
        let listing = build_listing(&input("no", Some(&results)));
        let groups = chip_groups(&listing);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].header, "People");
    }

    #[test]
    fn picks_list_with_kind_badges_only_when_asked_happy() {
        let picks = [noor(), atlas()];
        let with = picked_options(&picks, true);
        assert_eq!(
            with[1].badge.as_ref().map(|b| b.text.as_str()),
            Some("Team")
        );
        let without = picked_options(&picks, false);
        assert!(without.iter().all(|o| o.badge.is_none()));
    }
}
