use crate::error::DomainError;
use crate::qso::Qso;
use crate::refs::{parse_park_list, ParkRef, SummitRef};

/// What the QSO was for. A contact can be a park activation and a contest at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activity {
    pub pota: Option<PotaActivity>,
    pub sota: Option<SotaActivity>,
    pub contest_id: Option<String>,
}

impl Activity {
    pub fn is_general(&self) -> bool {
        self.pota.is_none() && self.sota.is_none() && self.contest_id.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PotaActivity {
    pub role: PotaRole,
    pub my_parks: Vec<ParkRef>,
    pub their_parks: Vec<ParkRef>,
}

impl PotaActivity {
    /// More than one of the operator's parks on the same QSO (a two-fer or N-fer).
    pub fn is_n_fer(&self) -> bool {
        self.my_parks.len() > 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PotaRole {
    Activator,
    Hunter,
    ParkToPark,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SotaActivity {
    pub role: SotaRole,
    pub my_summit: Option<SummitRef>,
    pub their_summit: Option<SummitRef>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SotaRole {
    Activator,
    Chaser,
    SummitToSummit,
}

pub fn classify(qso: &Qso) -> Result<Activity, DomainError> {
    let pota = classify_pota(qso)?;
    let sota = classify_sota(qso)?;
    let contest_id = qso
        .contest_id
        .as_ref()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty());
    Ok(Activity {
        pota,
        sota,
        contest_id,
    })
}

fn classify_pota(qso: &Qso) -> Result<Option<PotaActivity>, DomainError> {
    let mine = match qso.my_sig.as_deref() {
        Some(sig) if sig.eq_ignore_ascii_case("POTA") => {
            Some(parse_park_list(qso.my_sig_info.as_deref().unwrap_or(""))?)
        }
        _ => None,
    };
    let theirs = match qso.sig.as_deref() {
        Some(sig) if sig.eq_ignore_ascii_case("POTA") => {
            Some(parse_park_list(qso.sig_info.as_deref().unwrap_or(""))?)
        }
        _ => None,
    };
    match (mine, theirs) {
        (None, None) => Ok(None),
        (Some(my_parks), None) => Ok(Some(PotaActivity {
            role: PotaRole::Activator,
            my_parks,
            their_parks: Vec::new(),
        })),
        (None, Some(their_parks)) => Ok(Some(PotaActivity {
            role: PotaRole::Hunter,
            my_parks: Vec::new(),
            their_parks,
        })),
        (Some(my_parks), Some(their_parks)) => Ok(Some(PotaActivity {
            role: PotaRole::ParkToPark,
            my_parks,
            their_parks,
        })),
    }
}

fn classify_sota(qso: &Qso) -> Result<Option<SotaActivity>, DomainError> {
    let mine = match qso.my_sig.as_deref() {
        Some(sig) if sig.eq_ignore_ascii_case("SOTA") => {
            Some(SummitRef::parse(qso.my_sig_info.as_deref().unwrap_or(""))?)
        }
        _ => None,
    };
    let theirs = match qso.sig.as_deref() {
        Some(sig) if sig.eq_ignore_ascii_case("SOTA") => {
            Some(SummitRef::parse(qso.sig_info.as_deref().unwrap_or(""))?)
        }
        _ => None,
    };
    match (mine, theirs) {
        (None, None) => Ok(None),
        (Some(my_summit), None) => Ok(Some(SotaActivity {
            role: SotaRole::Activator,
            my_summit: Some(my_summit),
            their_summit: None,
        })),
        (None, Some(their_summit)) => Ok(Some(SotaActivity {
            role: SotaRole::Chaser,
            my_summit: None,
            their_summit: Some(their_summit),
        })),
        (Some(my_summit), Some(their_summit)) => Ok(Some(SotaActivity {
            role: SotaRole::SummitToSummit,
            my_summit: Some(my_summit),
            their_summit: Some(their_summit),
        })),
    }
}
