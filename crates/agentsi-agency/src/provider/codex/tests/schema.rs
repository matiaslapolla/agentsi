//! The parts of the schema of `codex app-server` that AgentSI uses, and the checks against
//! them. `tests/fixtures/codex/schema.json` is the committed copy. To renew it, run the test
//! `the_committed_schema_is_the_one_of_the_program` with `AGENTSI_UPDATE_CODEX_SCHEMA=1`.

use super::super::session::{UNAUTHORIZED, USAGE_LIMITS};
use super::super::wire;
use schemars::JsonSchema;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The requests of AgentSI, each with the type of its answer. `config/read` has no type here:
/// its answer holds the whole configuration, and `real` covers the two fields in use.
const REQUESTS: [(&str, Option<&str>); 11] = [
    ("initialize", Some("InitializeResponse")),
    ("account/read", Some("GetAccountResponse")),
    ("model/list", Some("ModelListResponse")),
    ("config/read", None),
    ("server/diagnostics", Some("ServerDiagnosticsResponse")),
    ("thread/start", Some("ThreadStartResponse")),
    ("thread/resume", Some("ThreadResumeResponse")),
    ("mcpServerStatus/list", Some("ListMcpServerStatusResponse")),
    ("turn/start", Some("TurnStartResponse")),
    ("turn/interrupt", Some("TurnInterruptResponse")),
    (
        "thread/backgroundTerminals/clean",
        Some("ThreadBackgroundTerminalsCleanResponse"),
    ),
];

const NOTIFICATIONS: [&str; 12] = [
    "thread/started",
    "turn/started",
    "turn/completed",
    "item/started",
    "item/completed",
    "item/agentMessage/delta",
    "thread/tokenUsage/updated",
    "error",
    "account/rateLimits/updated",
    "serverRequest/resolved",
    "mcpServer/startupStatus/updated",
    "thread/status/changed",
];

/// The list of the notifications leaves this one out, and it has a file of its own.
const RAW_ITEM: (&str, &str) = (
    "rawResponseItem/completed",
    "RawResponseItemCompletedNotification",
);

const SERVER_REQUESTS: [(&str, &str); 4] = [
    (
        "item/commandExecution/requestApproval",
        "CommandExecutionRequestApprovalResponse",
    ),
    (
        "item/fileChange/requestApproval",
        "FileChangeRequestApprovalResponse",
    ),
    (
        "item/permissions/requestApproval",
        "PermissionsRequestApprovalResponse",
    ),
    ("item/tool/requestUserInput", "ToolRequestUserInputResponse"),
];

fn file() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex/schema.json")
}

fn schema() -> &'static Value {
    static SCHEMA: OnceLock<Value> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        serde_json::from_str(&std::fs::read_to_string(file()).expect("the schema copy"))
            .expect("the schema copy is JSON")
    })
}

/// Fails unless `message` is what the schema permits. `answers` is the method that an answer
/// belongs to. `from_codex` says who wrote the message.
pub fn assert_valid(message: &Value, answers: Option<&str>, from_codex: bool) {
    let s = schema();
    let method = message["method"].as_str();
    let (part, key, name) = match (method, answers) {
        (Some(m), _) if !from_codex && message["id"].is_null() => {
            assert_eq!(m, "initialized", "an unknown notification of AgentSI");
            return;
        }
        (Some(m), _) => {
            let part = match (from_codex, message["id"].is_null()) {
                (false, _) => "requests",
                (true, true) => "notifications",
                (true, false) => "serverRequests",
            };
            (part, "params", m)
        }
        (None, Some(m)) => (
            if from_codex {
                "requests"
            } else {
                "serverRequests"
            },
            "result",
            m,
        ),
        (None, None) => panic!("no method for the answer {message}"),
    };
    if key == "result" && !message["error"].is_null() {
        return;
    }
    let expected = &s[part][name][key];
    assert!(!expected.is_null(), "{name} is not in the schema copy");
    if let Err(why) = valid(expected, &message[key], name, &Value::Null) {
        panic!("{why}\nin {message}");
    }
}

fn target<'a>(schema: &'a Value, defs: &'a Value) -> &'a Value {
    match schema["$ref"].as_str() {
        Some(r) => target(&defs[r.rsplit('/').next().unwrap()], defs),
        None => schema,
    }
}

/// A JSON Schema check for the keywords that the schema of Codex uses. It is stricter than the
/// standard: a property that the schema does not name is an error, so a renamed field fails.
/// `shared` holds the properties that stand next to the variants of a `oneOf`.
fn valid(s: &Value, v: &Value, at: &str, shared: &Value) -> Result<(), String> {
    let s = target(s, &schema()["definitions"]);
    if let Some(all) = s["allOf"].as_array() {
        for one in all {
            valid(one, v, at, shared)?;
        }
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(any) = s[key].as_array() {
            let errors: Vec<String> = any
                .iter()
                .filter_map(|o| valid(o, v, at, &s["properties"]).err())
                .collect();
            if errors.len() == any.len() {
                return Err(format!("{at}: no variant fits: {}", errors.join(" | ")));
            }
        }
    }
    if let Some(allowed) = s["enum"].as_array()
        && !allowed.contains(v)
    {
        return Err(format!("{at}: {v} is not one of {allowed:?}"));
    }
    let types: Vec<&str> = match &s["type"] {
        Value::String(t) => vec![t],
        Value::Array(t) => t.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    let fits = |t: &&str| match *t {
        "null" => v.is_null(),
        "boolean" => v.is_boolean(),
        "integer" => v.is_i64() || v.is_u64(),
        "number" => v.is_number(),
        "string" => v.is_string(),
        "array" => v.is_array(),
        "object" => v.is_object(),
        other => panic!("{at}: the check does not know the type {other}"),
    };
    if !types.is_empty() && !types.iter().any(fits) {
        return Err(format!("{at}: {v} is not a {types:?}"));
    }
    if let (Some(items), Some(values)) = (s.get("items"), v.as_array()) {
        for (i, one) in values.iter().enumerate() {
            valid(items, one, &format!("{at}[{i}]"), &Value::Null)?;
        }
    }
    let Some(object) = v.as_object() else {
        return Ok(());
    };
    for name in s["required"].as_array().into_iter().flatten() {
        if !object.contains_key(name.as_str().unwrap()) {
            return Err(format!("{at}: {name} is missing"));
        }
    }
    let more = &s["additionalProperties"];
    for (name, value) in object {
        let at = format!("{at}.{name}");
        match s["properties"].get(name) {
            Some(p) => valid(p, value, &at, &Value::Null)?,
            None if more.is_object() => valid(more, value, &at, &Value::Null)?,
            None if *more == true => {}
            // The variants looked at it.
            None if s["oneOf"].is_array() || s["anyOf"].is_array() => {}
            None if shared.get(name).is_some() => {}
            None if s["properties"].is_object() => return Err(format!("{at}: unknown property")),
            None => {}
        }
    }
    Ok(())
}

/// Fails when Codex can send something that the type `T` cannot read, or when `T` names a
/// field that the schema does not have.
fn assert_reads<T: JsonSchema>(theirs: &Value) {
    let ours = serde_json::to_value(schemars::schema_for!(T)).unwrap();
    let name = ours["title"].as_str().unwrap().to_string();
    let mut errors = Vec::new();
    reads(&ours, &ours["$defs"], theirs, &name, &mut errors);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// The variants of a schema without `null`, and true when `null` is one of them.
fn variants<'a>(s: &'a Value, defs: &'a Value) -> (Vec<&'a Value>, bool) {
    let s = target(s, defs);
    if let Some([one]) = s["allOf"].as_array().map(Vec::as_slice) {
        return variants(one, defs);
    }
    let Some(any) = s["anyOf"].as_array().or(s["oneOf"].as_array()) else {
        let null = s["type"] == "null"
            || s["type"]
                .as_array()
                .is_some_and(|t| t.contains(&json!("null")));
        return (if s["type"] == "null" { vec![] } else { vec![s] }, null);
    };
    let mut out = (Vec::new(), false);
    for one in any {
        let (more, null) = variants(one, defs);
        out.0.extend(more);
        out.1 |= null;
    }
    out
}

fn tag(s: &Value) -> Option<&str> {
    let t = &s["properties"]["type"];
    t["const"].as_str().or(t["enum"][0].as_str())
}

fn words(s: &[&Value]) -> Vec<String> {
    let word = |v: &Value| v.as_str().map(String::from);
    s.iter()
        .flat_map(|s| match &s["enum"] {
            Value::Array(a) => a.iter().filter_map(word).collect(),
            _ => word(&s["const"]).into_iter().collect::<Vec<_>>(),
        })
        .collect()
}

fn reads(ours: &Value, defs: &Value, theirs: &Value, at: &str, errors: &mut Vec<String>) {
    let (o, o_null) = variants(ours, defs);
    let (t, t_null) = variants(theirs, &schema()["definitions"]);
    // `Value` reads everything.
    if o.iter()
        .all(|s| s.get("type").is_none() && s.get("properties").is_none() && words(&[s]).is_empty())
    {
        return;
    }
    if t_null && !o_null {
        errors.push(format!("{at}: Codex can send null"));
    }
    if o.iter().any(|s| tag(s).is_some()) {
        for one in o.iter().filter(|s| tag(s) != Some("other")) {
            let name = tag(one).unwrap();
            match t.iter().find(|s| tag(s) == Some(name)) {
                Some(their) => object(one, defs, their, &format!("{at}.{name}"), errors),
                None => errors.push(format!("{at}: Codex has no {name}")),
            }
        }
        return;
    }
    let (our_words, their_words) = (words(&o), words(&t));
    if !our_words.is_empty() {
        for w in their_words.iter().filter(|w| !our_words.contains(w)) {
            errors.push(format!("{at}: AgentSI does not know {w}"));
        }
        if their_words.is_empty() {
            errors.push(format!("{at}: Codex sends no fixed word"));
        }
        return;
    }
    let basic = |s: &Value| match &s["type"] {
        Value::Array(a) => a.iter().find(|t| *t != "null").cloned(),
        Value::String(_) => Some(s["type"].clone()),
        _ => None,
    };
    let [our] = o[..] else {
        errors.push(format!("{at}: the check does not know this type"));
        return;
    };
    for their in t {
        if basic(our) != basic(their) {
            errors.push(format!("{at}: Codex sends {:?}", basic(their)));
        } else if our["properties"].is_object() {
            object(our, defs, their, at, errors);
        } else if our["items"].is_object() {
            reads(
                &our["items"],
                defs,
                &their["items"],
                &format!("{at}[]"),
                errors,
            );
        }
    }
}

fn object(ours: &Value, defs: &Value, theirs: &Value, at: &str, errors: &mut Vec<String>) {
    let has = |s: &Value, name: &str| {
        s["required"]
            .as_array()
            .is_some_and(|r| r.iter().any(|n| n == name))
    };
    for (name, our) in ours["properties"].as_object().into_iter().flatten() {
        let at = format!("{at}.{name}");
        let Some(their) = theirs["properties"].get(name) else {
            errors.push(format!("{at}: Codex has no such field"));
            continue;
        };
        if has(ours, name) && !has(theirs, name) {
            errors.push(format!("{at}: Codex can leave it out"));
        }
        if name != "type" {
            reads(our, defs, their, &at, errors);
        }
    }
}

#[test]
fn every_type_reads_what_codex_sends() {
    let s = schema();
    let result = |m: &str| &s["requests"][m]["result"];
    assert_reads::<wire::Initialized>(result("initialize"));
    assert_reads::<wire::AccountRead>(result("account/read"));
    assert_reads::<wire::ModelList>(result("model/list"));
    assert_reads::<wire::Diagnostics>(result("server/diagnostics"));
    assert_reads::<wire::ThreadOpened>(result("thread/start"));
    assert_reads::<wire::ThreadOpened>(result("thread/resume"));
    assert_reads::<wire::McpStatusList>(result("mcpServerStatus/list"));
    assert_reads::<wire::TurnChanged>(result("turn/start"));

    let note = |m: &str| &s["notifications"][m]["params"];
    assert_reads::<wire::TurnChanged>(note("turn/completed"));
    assert_reads::<wire::ItemChanged>(note("item/started"));
    assert_reads::<wire::ItemChanged>(note("item/completed"));
    assert_reads::<wire::TextDelta>(note("item/agentMessage/delta"));
    assert_reads::<wire::TokenUsageUpdated>(note("thread/tokenUsage/updated"));
    assert_reads::<wire::ErrorNote>(note("error"));
    assert_reads::<wire::RateLimitsUpdated>(note("account/rateLimits/updated"));
    assert_reads::<wire::RequestResolved>(note("serverRequest/resolved"));
    assert_reads::<wire::McpStartup>(note("mcpServer/startupStatus/updated"));
    assert_reads::<wire::RawItem>(note("rawResponseItem/completed"));

    let ask = |m: &str| &s["serverRequests"][m]["params"];
    assert_reads::<wire::CommandApproval>(ask("item/commandExecution/requestApproval"));
    assert_reads::<wire::FileApproval>(ask("item/fileChange/requestApproval"));
}

#[test]
fn the_words_that_agentsi_compares_are_words_of_codex() {
    let defs = &schema()["definitions"];
    let known = |name: &str| words(&variants(&defs[name], defs).0);
    for word in USAGE_LIMITS.iter().chain([&UNAUTHORIZED]) {
        assert!(
            known("CodexErrorInfo").contains(&word.to_string()),
            "{word}"
        );
    }
    assert!(known("McpServerStartupState").contains(&"failed".to_string()));
    assert!(known("McpServerConnectionStatus").contains(&"disabled".to_string()));
    let sandboxes = variants(&defs["SandboxPolicy"], defs).0;
    for kind in ["dangerFullAccess", "readOnly", "workspaceWrite"] {
        assert!(sandboxes.iter().any(|s| tag(s) == Some(kind)), "{kind}");
    }
}

#[test]
#[should_panic(expected = "unknown property")]
fn a_field_that_codex_does_not_have_fails_the_check() {
    let message = json!({"id": 1, "method": "turn/interrupt",
        "params": {"threadId": "t", "turnId": "u", "turn": "u"}});
    assert_valid(&message, None, false);
}

#[test]
#[should_panic(expected = "Codex has no such field")]
fn a_type_with_another_field_fails_the_check() {
    #[derive(JsonSchema)]
    #[allow(dead_code)]
    struct Renamed {
        text: String,
    }
    assert_reads::<Renamed>(&schema()["notifications"]["item/agentMessage/delta"]["params"]);
}

/// The copy that the installed program gives now.
fn extract() -> Value {
    let dir = tempfile::tempdir().unwrap();
    let program = agentsi_proto::path::codex().expect("codex is installed");
    let run = |args: &[&str]| {
        let out = std::process::Command::new(&program)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let out = dir.path().to_str().unwrap();
    run(&[
        "app-server",
        "generate-json-schema",
        "--experimental",
        "--out",
        out,
    ]);
    let mut all = Map::new();
    let mut read = |path: PathBuf| -> Value {
        let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        strip(&mut v);
        if let Some(Value::Object(defs)) = v.as_object_mut().unwrap().remove("definitions") {
            all.extend(defs);
        }
        v
    };
    let methods = |v: &Value| -> Map<String, Value> {
        v["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| {
                let p = &o["properties"];
                let name = p["method"]["enum"][0].as_str().unwrap().to_string();
                (name, p["params"].clone())
            })
            .collect()
    };
    let requests = methods(&read(dir.path().join("ClientRequest.json")));
    let notes = methods(&read(dir.path().join("ServerNotification.json")));
    let asks = methods(&read(dir.path().join("ServerRequest.json")));
    let mut answer = |name: &str| {
        let places = ["v2", "v1", "."].map(|d| dir.path().join(d).join(format!("{name}.json")));
        read(places.into_iter().find(|p| p.is_file()).expect(name))
    };
    let mut out = json!({
        "version": run(&["--version"]).trim(),
        "requests": {}, "notifications": {}, "serverRequests": {}, "definitions": {},
    });
    for (m, result) in REQUESTS {
        out["requests"][m] = json!({"params": requests[m], "result": result.map(&mut answer)});
    }
    for m in NOTIFICATIONS {
        out["notifications"][m] = json!({"params": notes[m]});
    }
    out["notifications"][RAW_ITEM.0] = json!({"params": answer(RAW_ITEM.1)});
    for (m, result) in SERVER_REQUESTS {
        out["serverRequests"][m] = json!({"params": asks[m], "result": answer(result)});
    }
    let mut wanted = Vec::new();
    refs(&out, &mut wanted);
    while let Some(name) = wanted.pop() {
        if out["definitions"].get(&name).is_none() {
            refs(&all[&name], &mut wanted);
            out["definitions"][&name] = all[&name].clone();
        }
    }
    out["definitions"].as_object_mut().unwrap().sort_keys();
    out
}

/// Removes the texts, which would be most of the copy.
fn strip(v: &mut Value) {
    match v {
        Value::Object(o) => {
            for key in ["description", "title", "$schema"] {
                if o.get(key).is_some_and(Value::is_string) {
                    o.remove(key);
                }
            }
            o.values_mut().for_each(strip);
        }
        Value::Array(a) => a.iter_mut().for_each(strip),
        _ => {}
    }
}

fn refs(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(o) => {
            if let Some(r) = o.get("$ref").and_then(Value::as_str) {
                out.push(r.rsplit('/').next().unwrap().to_string());
            }
            o.values().for_each(|v| refs(v, out));
        }
        Value::Array(a) => a.iter().for_each(|v| refs(v, out)),
        _ => {}
    }
}

#[test]
#[ignore = "it needs the Codex version of the copy"]
fn the_committed_schema_is_the_one_of_the_program() {
    let now = extract();
    if std::env::var_os("AGENTSI_UPDATE_CODEX_SCHEMA").is_some() {
        let text = serde_json::to_string_pretty(&now).unwrap() + "\n";
        std::fs::write(file(), text).unwrap();
        return;
    }
    assert!(now == *schema(), "the schema of the program is another one");
}
