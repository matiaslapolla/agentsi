//! The `settings` namespace. [`crate::settings`] lists the settings and their values.

use crate::core_api::Empty;
use crate::method::{Catalog, Event, Method};
use crate::rpc::ErrorKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub fn register(c: &mut Catalog) {
    c.method::<SettingsGet>()
        .method::<SettingsSet>()
        .method::<SettingsList>();
    c.event::<SettingsChanged>();
}

pub struct SettingsGet;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SettingsGetParams {
    /// The sections to read, such as `appearance`. An empty list reads all of them.
    #[serde(default)]
    pub sections: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SettingsValues {
    /// The stored values by key, such as `appearance.theme`. A setting with its default is not
    /// in the map.
    pub values: Map<String, Value>,
}

impl Method for SettingsGet {
    const NAME: &'static str = "settings.get";
    const DESCRIPTION: &'static str = "Reads the stored settings.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::Unavailable];
    type Params = SettingsGetParams;
    type Result = SettingsValues;
}

pub struct SettingsSet;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SettingChange {
    /// `<section>.<name>`, or deeper for one part of a value: `pill.models.keep`.
    pub key: String,
    /// The new value. `null` goes back to the default.
    pub value: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SettingsSetParams {
    pub changes: Vec<SettingChange>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SettingsKeys {
    /// The stored keys that changed.
    pub keys: Vec<String>,
}

impl Method for SettingsSet {
    const NAME: &'static str = "settings.set";
    const DESCRIPTION: &'static str = "Checks and stores settings, all of them or none. It sends \
        `settings.changed` with the keys that changed. An unknown key or a wrong value is `invalid`, \
        and the message says which values work.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::Invalid, ErrorKind::Unavailable];
    type Params = SettingsSetParams;
    type Result = SettingsKeys;
}

pub struct SettingsList;

/// One setting for a person.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SettingInfo {
    pub key: String,
    /// The value in use: the stored one, else the default. `null`: none.
    pub value: Value,
    /// True when the value is stored.
    pub stored: bool,
    pub about: String,
    /// Only the window changes it.
    pub window: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SettingsListResult {
    pub settings: Vec<SettingInfo>,
}

impl Method for SettingsList {
    const NAME: &'static str = "settings.list";
    const DESCRIPTION: &'static str = "Lists each setting with its value and what it does.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::Unavailable];
    type Params = Empty;
    type Result = SettingsListResult;
}

pub struct SettingsChanged;

impl Event for SettingsChanged {
    const NAME: &'static str = "settings.changed";
    const DESCRIPTION: &'static str =
        "Settings changed. A client reads them again with `settings.get`.";
    type Params = SettingsKeys;
}
