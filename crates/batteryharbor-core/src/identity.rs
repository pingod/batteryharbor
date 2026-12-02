//! Stable identities for physical receivers and the logical slots behind them.
//!
//! A logical identity is `batteryharbor.<vid>:<pid>:<location>.<slot>`: the physical part
//! names the USB receiver (vendor, product, port path), the slot names the device behind it.
//! Preferences and cached readings hang off the logical identity, so when a dongle moves to
//! another port the adoption rule below carries them across.

/// Prefix of every logical identity.
pub const IDENTITY_PREFIX: &str = "batteryharbor.";

/// The physical receiver part of a logical identity, or `None` for anything that is not one.
pub fn physical_id(identity: &str) -> Option<&str> {
    let rest = identity.strip_prefix(IDENTITY_PREFIX)?;
    let dot = rest.rfind('.')?;
    let physical = &rest[..dot];
    if physical.is_empty() {
        None
    } else {
        Some(physical)
    }
}

/// `vid:pid` of a physical id, dropping the port path.
pub fn model_of(physical: &str) -> Option<&str> {
    let mut parts = physical.split(':');
    let vendor = parts.next()?;
    let product = parts.next()?;
    if parts.count() != 1 || vendor.is_empty() || product.is_empty() {
        return None;
    }
    Some(&physical[..vendor.len() + 1 + product.len()])
}

/// `slot` of a logical identity.
pub fn slot_of(identity: &str) -> Option<&str> {
    identity.rsplit('.').next()
}

/// One identity that moved from an old receiver to a new one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adoption {
    pub old: String,
    pub new: String,
}

/// The adoption rule, free of hardware so the ambiguity guard can be tested.
///
/// A logical identity is adopted only when exactly one receiver of the same model was known
/// before and exactly one receiver of that model is present now, and the old receiver is
/// gone. Two identical receivers make the match ambiguous, and a guess there would attach one
/// device's history to another device.
pub fn adoptable_identities(known: &[String], present: &[String]) -> Vec<Adoption> {
    use std::collections::BTreeMap;

    // model -> physical receiver -> its logical identities
    let mut groups: BTreeMap<&str, BTreeMap<&str, Vec<&str>>> = BTreeMap::new();
    for identity in known {
        let Some(physical) = physical_id(identity) else {
            continue;
        };
        let Some(model) = model_of(physical) else {
            continue;
        };
        groups
            .entry(model)
            .or_default()
            .entry(physical)
            .or_default()
            .push(identity);
    }

    let mut result = Vec::new();
    for (model, old_receivers) in groups {
        if old_receivers.len() != 1 {
            continue;
        }
        let Some((old_physical, old_slots)) = old_receivers.first_key_value() else {
            continue;
        };
        if present.iter().any(|physical| physical == old_physical) {
            continue;
        }
        let candidates: Vec<&str> = present
            .iter()
            .map(String::as_str)
            .filter(|physical| model_of(physical) == Some(model))
            .collect();
        if candidates.len() != 1 {
            continue;
        }
        let new_physical = candidates[0];
        for old in old_slots {
            let Some(slot) = slot_of(old) else {
                continue;
            };
            result.push(Adoption {
                old: (*old).to_string(),
                new: format!("{IDENTITY_PREFIX}{new_physical}.{slot}"),
            });
        }
    }
    result.sort_by(|left, right| left.old.cmp(&right.old));
    result
}

/// Builds the logical identity for a physical receiver and slot.
pub fn logical_id(physical: &str, slot: usize) -> String {
    format!("{IDENTITY_PREFIX}{physical}.{slot}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_physical_part_is_everything_before_the_last_dot() {
        assert_eq!(
            physical_id("batteryharbor.046d:c547:51576832.1"),
            Some("046d:c547:51576832")
        );
        assert_eq!(physical_id("bt:0F1E2D3C"), None);
        assert_eq!(physical_id("batteryharbor."), None);
        assert_eq!(physical_id("batteryharbor"), None);
    }

    #[test]
    fn the_model_drops_the_port_path() {
        assert_eq!(model_of("046d:c547:51576832"), Some("046d:c547"));
        assert_eq!(model_of("046d:c547"), None, "no port path");
        assert_eq!(model_of("046d:c547:a:b"), None, "extra field");
    }

    #[test]
    fn a_moved_dongle_adopts_its_old_identity() {
        let old = "batteryharbor.046d:c547:00110000.1";
        let adopted = adoptable_identities(&[old.to_string()], &["046d:c547:00220000".to_string()]);
        assert_eq!(
            adopted,
            vec![Adoption {
                old: old.to_string(),
                new: "batteryharbor.046d:c547:00220000.1".to_string(),
            }]
        );
    }

    #[test]
    fn two_slots_of_one_receiver_move_together() {
        let one = "batteryharbor.046d:c547:00110000.1".to_string();
        let two = "batteryharbor.046d:c547:00110000.2".to_string();
        let adopted = adoptable_identities(&[one, two], &["046d:c547:00220000".to_string()]);
        let news: Vec<&str> = adopted.iter().map(|pair| pair.new.as_str()).collect();
        assert_eq!(
            news,
            [
                "batteryharbor.046d:c547:00220000.1",
                "batteryharbor.046d:c547:00220000.2"
            ]
        );
    }

    #[test]
    fn ambiguous_candidates_are_never_adopted() {
        let old = "batteryharbor.046d:c547:00110000.1".to_string();
        let present = [
            "046d:c547:00220000".to_string(),
            "046d:c547:00330000".to_string(),
        ];
        assert!(
            adoptable_identities(&[old], &present).is_empty(),
            "two identical receivers must not be guessed"
        );
    }

    #[test]
    fn same_model_receivers_with_different_slots_are_still_ambiguous() {
        let first = "batteryharbor.046d:c547:00110000.1".to_string();
        let second = "batteryharbor.046d:c547:00220000.2".to_string();
        assert!(
            adoptable_identities(&[first, second], &["046d:c547:00330000".to_string()]).is_empty(),
            "a new receiver must not inherit a mix of slots from two old receivers"
        );
    }

    #[test]
    fn a_receiver_still_present_is_not_adopted() {
        let old = "batteryharbor.046d:c547:00110000.1".to_string();
        assert!(adoptable_identities(&[old], &["046d:c547:00110000".to_string()]).is_empty());
    }

    #[test]
    fn a_different_product_is_never_adopted() {
        let old = "batteryharbor.046d:c547:00110000.1".to_string();
        assert!(
            adoptable_identities(&[old], &["046d:c548:00220000".to_string()]).is_empty(),
            "another receiver model is another device"
        );
    }

    #[test]
    fn unknown_identity_formats_are_ignored() {
        assert!(
            adoptable_identities(
                &["nonsense".to_string()],
                &["046d:c547:00220000".to_string()]
            )
            .is_empty()
        );
    }

    #[test]
    fn logical_ids_round_trip() {
        assert_eq!(
            logical_id("046d:c547:51576832", 1),
            "batteryharbor.046d:c547:51576832.1"
        );
        assert_eq!(slot_of("batteryharbor.046d:c547:51576832.1"), Some("1"));
    }
}
