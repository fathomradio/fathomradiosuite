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

/// A `USERDEFn` header declaration: the name of a user-defined field, its data
/// type, and the enumeration or range written after the comma (`{S,M,L}` or
/// `{5:20}`), kept as the file wrote it. Records carry user-defined fields by
/// name, so an export has to declare them again or another program cannot read them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserDef {
    /// Upper case, as the parser gives record field names.
    pub name: String,
    pub type_indicator: Option<String>,
    pub values: Option<String>,
}

impl UserDef {
    /// The declaration in a header field named `USERDEF` and a number, or `None`
    /// for any other field or an empty name.
    pub fn from_header_field(field: &AdifField) -> Option<Self> {
        let number = field.name.strip_prefix("USERDEF")?;
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let (name, values) = match field.value.split_once(',') {
            Some((name, values)) => (name, Some(values.trim().to_string())),
            None => (field.value.as_str(), None),
        };
        let name = name.trim().to_ascii_uppercase();
        if name.is_empty() {
            return None;
        }
        Some(Self {
            name,
            type_indicator: field.type_indicator.clone(),
            values: values.filter(|v| !v.is_empty()),
        })
    }

    /// The header field that declares this as `USERDEF{number}`.
    pub fn to_header_field(&self, number: usize) -> AdifField {
        let value = match &self.values {
            Some(values) => format!("{},{values}", self.name),
            None => self.name.clone(),
        };
        AdifField {
            name: format!("USERDEF{number}"),
            type_indicator: self.type_indicator.clone(),
            value,
        }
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
    fn user_def_reads_and_writes_the_declaration() {
        let field = AdifField::new("USERDEF2", "SweaterSize,{S,M,L}").with_type("E");
        let def = UserDef::from_header_field(&field).unwrap();
        assert_eq!(def.name, "SWEATERSIZE");
        assert_eq!(def.values.as_deref(), Some("{S,M,L}"));
        assert_eq!(def.type_indicator.as_deref(), Some("E"));
        let again = def.to_header_field(1);
        assert_eq!(again.name, "USERDEF1");
        assert_eq!(again.value, "SWEATERSIZE,{S,M,L}");
        assert_eq!(UserDef::from_header_field(&again), Some(def));

        let plain = UserDef::from_header_field(&AdifField::new("USERDEF1", "EPC")).unwrap();
        assert_eq!((plain.name.as_str(), plain.values), ("EPC", None));
        assert!(UserDef::from_header_field(&AdifField::new("USERDEFX", "EPC")).is_none());
        assert!(UserDef::from_header_field(&AdifField::new("USERDEF1", ",{1:2}")).is_none());
        assert!(UserDef::from_header_field(&AdifField::new("PROGRAMID", "X")).is_none());
    }

    #[test]
    fn app_field_name() {
        assert_eq!(app_field("rig"), "APP_FATHOMLOGGER_RIG");
    }
}
