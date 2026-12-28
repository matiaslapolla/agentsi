//! `settings.*`: read, check and store the settings. The rules are in `agentsi_proto::settings`.

use super::{Ctx, Router};
use crate::settings::{all, set as store};
use agentsi_proto::RpcError;
use agentsi_proto::core_api::Empty;
use agentsi_proto::settings::{self, Rule, SETTINGS, Values};
use agentsi_proto::settings_api::{
    SettingInfo, SettingsGet, SettingsGetParams, SettingsKeys, SettingsList, SettingsListResult,
    SettingsSet, SettingsSetParams, SettingsValues,
};
use agentsi_voice::voices::builtin_values;
use serde_json::Value;

pub fn register(r: Router) -> Router {
    r.add(SettingsGet, get)
        .add(SettingsSet, set)
        .add(SettingsList, list)
}

async fn blocking<T: Send + 'static>(
    ctx: &Ctx,
    f: impl FnOnce(&crate::state::Core) -> Result<T, RpcError> + Send + 'static,
) -> Result<T, RpcError> {
    let core = ctx.core.clone();
    crate::blocking::spawn(move || f(&core))
        .await
        .map_err(|e| RpcError::internal(e.to_string()))?
}

async fn get(ctx: Ctx, p: SettingsGetParams) -> Result<SettingsValues, RpcError> {
    let mut values = blocking(&ctx, all).await?;
    if !p.sections.is_empty() {
        values.retain(|k, _| {
            k.split_once('.')
                .is_some_and(|(section, _)| p.sections.iter().any(|s| s == section))
        });
    }
    Ok(SettingsValues { values })
}

async fn set(ctx: Ctx, p: SettingsSetParams) -> Result<SettingsKeys, RpcError> {
    let changes = p
        .changes
        .into_iter()
        .map(|c| (c.key, Some(c.value).filter(|v| !v.is_null())))
        .collect();
    let keys = blocking(&ctx, move |core| store(core, changes)).await?;
    Ok(SettingsKeys { keys })
}

async fn list(ctx: Ctx, _: Empty) -> Result<SettingsListResult, RpcError> {
    let values = blocking(&ctx, all).await?;
    Ok(SettingsListResult {
        settings: describe(&values),
    })
}

/// Each setting that the program knows. A section with free names lists the names that exist.
fn describe(values: &Values) -> Vec<SettingInfo> {
    let mut out = Vec::new();
    for s in SETTINGS {
        let mut keys: Vec<&str> = vec![s.key];
        if let Some(section) = s.key.strip_suffix('*') {
            keys = values
                .keys()
                .chain(builtin_values().keys())
                .map(String::as_str)
                .filter(|k| k.starts_with(section))
                .collect();
            keys.sort_unstable();
            keys.dedup();
        }
        for key in keys {
            let stored = values.get(key);
            out.push(SettingInfo {
                key: key.into(),
                value: stored
                    .or_else(|| builtin_values().get(key))
                    .cloned()
                    .or_else(|| settings::default(key))
                    .unwrap_or(Value::Null),
                stored: stored.is_some(),
                about: s.about.into(),
                window: matches!(s.rule, Rule::Window),
            });
        }
    }
    out
}
