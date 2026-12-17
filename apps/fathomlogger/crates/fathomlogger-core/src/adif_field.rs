use serde::{Deserialize, Serialize};

/// One ADIF field, in file order.
///
/// `value` is the raw field text. `type_indicator` is the optional ADIF data-type
/// character (`D`, `T`, `N`, `S`, `I`, `M`, `E`, `L`, `B`, or whatever the file used).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdifField {
    pub name: String,
    pub type_indicator: Option<String>,
    pub value: String,
}

impl AdifField {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            type_indicator: None,
            value: value.into(),
        }
    }

    pub fn with_type(mut self, type_indicator: impl Into<String>) -> Self {
        self.type_indicator = Some(type_indicator.into());
        self
    }
}

/// Application-defined field name for this program: `APP_FATHOMLOGGER_<FIELD>`.
pub fn app_field(name: &str) -> String {
    format!("APP_FATHOMLOGGER_{}", name.trim().to_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_field_name() {
        assert_eq!(app_field("rig"), "APP_FATHOMLOGGER_RIG");
    }
}
