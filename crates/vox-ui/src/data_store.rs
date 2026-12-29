use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Default, PartialEq)]
pub enum UiValue {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Icon(u32),
}

impl UiValue {
    pub fn as_bool(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(value) => *value,
            Self::Int(value) => *value != 0,
            Self::Float(value) => *value != 0.0 && !value.is_nan(),
            Self::Text(value) => !value.is_empty(),
            Self::Icon(value) => *value != 0,
        }
    }

    pub fn as_f64(&self) -> f64 {
        match self {
            Self::Null => 0.0,
            Self::Bool(value) => {
                if *value {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Int(value) => *value as f64,
            Self::Float(value) => *value,
            Self::Text(value) => value.parse::<f64>().unwrap_or(0.0),
            Self::Icon(value) => *value as f64,
        }
    }

    pub fn as_i64(&self) -> i64 {
        match self {
            Self::Null => 0,
            Self::Bool(value) => i64::from(*value),
            Self::Int(value) => *value,
            Self::Float(value) => *value as i64,
            Self::Text(value) => value.parse::<i64>().unwrap_or(0),
            Self::Icon(value) => *value as i64,
        }
    }

    pub fn as_icon_layer(&self) -> Option<u32> {
        match self {
            Self::Icon(layer) => Some(*layer),
            Self::Int(value) if *value >= 0 => Some(*value as u32),
            _ => None,
        }
    }

    pub fn as_display_string(&self, precision: Option<usize>) -> String {
        match self {
            Self::Null => String::new(),
            Self::Bool(value) => {
                if *value {
                    "true".to_owned()
                } else {
                    "false".to_owned()
                }
            }
            Self::Int(value) => {
                if let Some(digits) = precision {
                    format!("{:.digits$}", *value as f64)
                } else {
                    value.to_string()
                }
            }
            Self::Float(value) => {
                if let Some(digits) = precision {
                    format!("{:.digits$}", value)
                } else {
                    format!("{value}")
                }
            }
            Self::Text(value) => value.clone(),
            Self::Icon(value) => value.to_string(),
        }
    }

    pub fn equals(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Null, Self::Null) => true,
            (Self::Bool(left), Self::Bool(right)) => left == right,
            (Self::Int(left), Self::Int(right)) => left == right,
            (Self::Float(left), Self::Float(right)) => left == right,
            (Self::Int(left), Self::Float(right)) => (*left as f64) == *right,
            (Self::Float(left), Self::Int(right)) => *left == (*right as f64),
            (Self::Text(left), Self::Text(right)) => left == right,
            (Self::Icon(left), Self::Icon(right)) => left == right,
            (Self::Icon(left), Self::Int(right)) => (*left as i64) == *right,
            (Self::Int(left), Self::Icon(right)) => *left == (*right as i64),
            _ => false,
        }
    }
}

pub type UiRow = HashMap<String, UiValue>;

#[derive(Clone, Debug, Default)]
pub struct UiDataStore {
    values: HashMap<String, UiValue>,
    lists: HashMap<String, Vec<UiRow>>,
    revision: u64,
    dirty_keys: HashSet<String>,
}

impl UiDataStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, key: impl Into<String>, value: UiValue) {
        let key = key.into();
        if let Some(existing) = self.values.get(&key)
            && existing == &value
        {
            return;
        }
        self.values.insert(key.clone(), value);
        self.dirty_keys.insert(key);
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn set_list(&mut self, key: impl Into<String>, rows: Vec<UiRow>) {
        let key = key.into();
        if let Some(existing) = self.lists.get(&key)
            && existing == &rows
        {
            return;
        }
        self.lists.insert(key.clone(), rows);
        self.dirty_keys.insert(key);
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn get(&self, key: &str) -> Option<&UiValue> {
        self.values.get(key)
    }

    pub fn resolve<'a>(
        &'a self,
        path: &str,
        item_scope: Option<(&str, &'a UiRow)>,
    ) -> Option<&'a UiValue> {
        if let Some((alias, row)) = item_scope
            && let Some(stripped) = path.strip_prefix('$')
            && let Some(rest) = stripped.strip_prefix(alias)
            && let Some(field) = rest.strip_prefix('.')
        {
            return row.get(field);
        }
        self.values.get(path)
    }

    pub fn get_list(&self, key: &str) -> Option<&[UiRow]> {
        self.lists.get(key).map(Vec::as_slice)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn take_dirty_keys(&mut self) -> HashSet<String> {
        std::mem::take(&mut self.dirty_keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_store_tracks_revision_only_on_change() {
        let mut store = UiDataStore::new();
        assert_eq!(store.revision(), 0);
        store.set("player.health", UiValue::Float(10.0));
        assert_eq!(store.revision(), 1);
        store.set("player.health", UiValue::Float(10.0));
        assert_eq!(store.revision(), 1);
        store.set("player.health", UiValue::Float(8.0));
        assert_eq!(store.revision(), 2);
        let dirty = store.take_dirty_keys();
        assert!(dirty.contains("player.health"));
        assert!(store.take_dirty_keys().is_empty());
    }

    #[test]
    fn data_store_resolves_local_item_scope() {
        let store = UiDataStore::new();
        let mut row = UiRow::new();
        row.insert("name".to_owned(), UiValue::Text("Madeira".to_owned()));
        let resolved = store.resolve("$slot.name", Some(("slot", &row)));
        assert_eq!(resolved, Some(&UiValue::Text("Madeira".to_owned())));
    }
}
