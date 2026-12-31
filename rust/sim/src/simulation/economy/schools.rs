// SPDX-License-Identifier: GPL-3.0-or-later

//! The city's schools (`ECON-78`, `docs/economy.md#schools-econ-78`): the rule of a school
//! building. A profile of the kind `school` states its places and what it gives; its enrolled
//! pupils (`Building::enrolled`) fund its jobs, and `households/enrolment.rs` gives the places.
//! And its hospitals (`CIV-04`, `docs/economy.md#illness-and-hospitals-civ-04`), of the kind `hospital`: beds
//! instead of places, and the patients in them (`Building::patients`) fund the jobs.

use super::definitions::EconomyProfileRuntimeKind;

/// `building.service_class` of a school.
pub(crate) const EDUCATION_SERVICE_CLASS: &str = "education";
/// `building.service_class` of a hospital.
pub(crate) const HEALTHCARE_SERVICE_CLASS: &str = "healthcare";

/// Why a building cannot be exported or placed as a school (`ECON-78`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchoolFault {
    /// The class `education` without a profile of the kind `school`.
    ProfileKind,
    /// A profile of the kind `school` on another class.
    ServiceClass,
}

impl SchoolFault {
    /// The refusal in words, for the export, the asset check and placement.
    pub fn message(self) -> &'static str {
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
    go_together(
        service_class.is_some_and(|class| class.trim() == EDUCATION_SERVICE_CLASS),
        profile == Some(EconomyProfileRuntimeKind::School),
        SchoolFault::ProfileKind,
        SchoolFault::ServiceClass,
    )
}

/// Why a building cannot be exported or placed as a hospital (`CIV-04`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HospitalFault {
    /// The class `healthcare` without a profile of the kind `hospital`.
    ProfileKind,
    /// A profile of the kind `hospital` on another class.
    ServiceClass,
}

impl HospitalFault {
    /// The refusal in words, for the export, the asset check and placement.
    pub fn message(self) -> &'static str {
        match self {
            Self::ProfileKind => "a hospital needs an economy profile of the kind hospital",
            Self::ServiceClass => "a hospital profile needs service_class healthcare",
        }
    }
}

/// The one rule of a hospital (`CIV-04`), as [`school_rule`] is a school's: the class and a
/// profile of the kind `hospital` go together. A building that is neither passes. O(1).
pub(crate) fn hospital_rule(
    service_class: Option<&str>,
    profile: Option<EconomyProfileRuntimeKind>,
) -> Result<(), HospitalFault> {
    go_together(
        service_class.is_some_and(|class| class.trim() == HEALTHCARE_SERVICE_CLASS),
        profile == Some(EconomyProfileRuntimeKind::Hospital),
        HospitalFault::ProfileKind,
        HospitalFault::ServiceClass,
    )
}

// A service class and its profile kind, both there or neither; else the fault of the missing one.
fn go_together<F>(class: bool, kind: bool, no_kind: F, no_class: F) -> Result<(), F> {
    match (class, kind) {
        (true, false) => Err(no_kind),
        (false, true) => Err(no_class),
        _ => Ok(()),
    }
}
