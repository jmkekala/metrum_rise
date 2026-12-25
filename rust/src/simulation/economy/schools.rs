// SPDX-License-Identifier: GPL-3.0-or-later

//! The city's schools (`ECON-78`, `docs/economy.md#schools-econ-78`): the rule of a school
//! building. A profile of the kind `school` states its places and what it gives; its enrolled
//! pupils (`Building::enrolled`) fund its jobs, and `households/enrolment.rs` gives the places.

use super::definitions::EconomyProfileRuntimeKind;

/// `building.service_class` of a school.
pub(crate) const EDUCATION_SERVICE_CLASS: &str = "education";

/// Why a building cannot be exported or placed as a school (`ECON-78`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SchoolFault {
    /// The class `education` without a profile of the kind `school`.
    ProfileKind,
    /// A profile of the kind `school` on another class.
    ServiceClass,
}

impl SchoolFault {
    /// The refusal in words, for the export, the asset check and placement.
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::ProfileKind => "a school needs an economy profile of the kind school",
            Self::ServiceClass => "a school profile needs service_class education",
        }
    }
}

/// The one rule of a school (`ECON-78`), for the export, the asset check and placement: the
/// class and a profile of the kind `school` go together; its places and workers are the loader's
/// rule. A building that is neither passes. O(1).
pub(crate) fn school_rule(
    service_class: Option<&str>,
    profile: Option<EconomyProfileRuntimeKind>,
) -> Result<(), SchoolFault> {
    let class = service_class.is_some_and(|class| class.trim() == EDUCATION_SERVICE_CLASS);
    match (class, profile == Some(EconomyProfileRuntimeKind::School)) {
        (true, false) => Err(SchoolFault::ProfileKind),
        (false, true) => Err(SchoolFault::ServiceClass),
        _ => Ok(()),
    }
}
