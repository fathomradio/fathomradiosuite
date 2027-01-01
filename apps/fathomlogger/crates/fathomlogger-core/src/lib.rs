//! Domain types for FathomLogger.
//!
//! This crate has no SQLite, no sockets, and no UI. The logbook thread in
//! [`spawn_logbook`] is the boundary the desktop shell will use so a keystroke
//! never waits on a write.

#![forbid(unsafe_code)]

mod activation;
mod activity;
mod adif_field;
mod antenna;
mod band;
mod bulk;
mod callaids;
mod callsign;
mod chances;
mod chaser;
mod condition;
mod confirm;
mod contest;
mod counted;
mod country;
mod edit;
mod entry;
mod error;
mod exchange;
mod field;
mod freq;
mod grid;
mod handoff;
mod heard;
mod mode;
mod prefix;
mod qsl;
mod qso;
mod qtc;
mod rates;
mod refs;
mod revision;
mod satellite;
mod search;
mod shift;
mod station;
mod store;
mod sync_job;
mod time;
mod was;
mod worked;

pub use activation::{says_qrt, Activation, ActivationStatus, Chase, Program};
pub use activity::{Activity, PotaActivity, PotaRole, SotaActivity, SotaRole};
pub use adif_field::{app_field, AdifField, UserDef};
pub use antenna::{
    antenna_difference, antenna_pairs, AntennaDifference, AntennaStay, Signal, SignalPair,
    PAIR_GAP_MS, SIGNAL_KEEP_MS,
};
pub use band::Band;
pub use bulk::{find_duplicates, BulkFix};
pub use callaids::{one_apart, CallHistory, CheckPartial, HistoryHint};
pub use callsign::Callsign;
pub use chances::{chances, chances_at, same_season, Chances, Sample, Share, SEASON_DAYS};
pub use chaser::{chaser_csv, summit_chases, SummitChase};
pub use confirm::{next_load, Confirmation, Matcher, PlaceFrom, PLACE_FIELDS};
pub use contest::{
    builtin_contests, fill_exchange_fields, letters_for, BandChangeLimit, BandScore, BoardRow,
    Claims, ContestDefinition, ContestRules, ContestScore, ContestSession, DupeScope, EntryClass,
    EntryPreview, Home, Judged, Multiplier, MultiplierRule, MultiplierScope, SpotStanding, Told,
};
pub use counted::{own_grid, Counted, CountedRule, Excluded};
pub use country::{mobile_note, Countries};
pub use edit::ContactEdit;
pub use entry::{
    build_qso, check_entry, EntryCheck, EntryLine, EntryProblem, DEFAULT_DUPE_MINUTES,
};
pub use error::{DomainError, StoreError};
pub use exchange::{
    is_state_or_province, read_exchange, read_listed, ExchangePart, PartKind, SECTIONS,
};
pub use field::{
    FieldBundle, FieldChoice, FieldConflict, FieldContact, FieldDifference, FieldHolding,
    FieldPass, FieldReview, FieldStanding, FieldTaken,
};
pub use freq::{mhz_string, parse_mhz_to_hz};
pub use grid::{km_between, Grid};
pub use handoff::{
    draft_from_spot, reconcile, same_contact, utc_from_ms, Draft, DraftNote, FreqSource, Reconcile,
    RigReading, Saved, SourceKey, SpotEvidence, CAT_FRESH_MS, DIAL_TOLERANCE_HZ,
};
pub use heard::{Happened, Heard, HEARD_KEEP_MS, STAY_GAP_MS, STAY_TOLERANCE_HZ};
pub use mode::{Mode, ModeFamily};
pub use prefix::wpx_prefix;
pub use qsl::{qsl_cards, QslCard, QslMark, QslRoute};
pub use qso::{check_report, QslSource, Qso, QsoId};
pub use qtc::{QtcLine, QtcRule, QtcSeries, QTC_SERIES};
pub use rates::{contest_rates, ContestRates, HourCount};
pub use refs::{iota_ok, parse_park_list, FloraRef, ParkRef, SummitRef};
pub use revision::{ChangeKind, Changed, QsoChange, QsoRevision};
pub use search::{
    county_form, county_key, search_tokens, ContactFilter, HistoryQuery, PLACE_FILTERS,
};
pub use shift::{
    is_shift_field, position_name, Shift, CORRECTED_BY_FIELD, ENTERED_BY_FIELD, LEFT_OUT_FIELD,
    POSITION_FIELD, TRANSMITTER_FIELD,
};
pub use station::{ProfileEdit, ProfilePlace, StationProfile};
pub use store::{refused, spawn_logbook, LogbookHandle, LogbookStore, MemoryLogbook};
pub use sync_job::{ConflictNote, SyncJob, SyncState, SyncSubject, SyncTarget};
pub use time::{UtcDate, UtcTime};
pub use was::{is_us_state, ALASKA_DXCC, CANADA_DXCC, HAWAII_DXCC, USA_DXCC, US_STATES};
pub use worked::WorkedSet;
