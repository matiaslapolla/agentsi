//! The settings as TOML, the form of the old files. The import reads a file with it, and the
//! window keeps its parsers.

use crate::settings::Values;
use serde_json::{Map, Number, Value};
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table};

/// The settings that the text of an old file `<section>.toml` holds. The error is one line.
pub fn values(section: &str, text: &str) -> Result<Values, String> {
    let doc: DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| e.message().replace('\n', " "))?;
    Ok(of_document(section, &doc))
}

/// The settings that `doc` holds, with the keys of `section`.
pub fn of_document(section: &str, doc: &DocumentMut) -> Values {
    doc.iter()
        .map(|(name, item)| (format!("{section}.{name}"), json_of_item(item)))
        .collect()
}

/// The document of `section`.
pub fn document(section: &str, values: &Values) -> DocumentMut {
    let prefix = format!("{section}.");
    let mut doc = DocumentMut::new();
    for (key, value) in values {
        if let Some(name) = key.strip_prefix(&prefix)
            && let Some(item) = item_of_json(value)
        {
            doc.insert(name, item);
        }
    }
    doc
}

fn json_of_item(item: &Item) -> Value {
    match item {
        Item::None => Value::Null,
        Item::Value(v) => json_of_value(v),
        Item::Table(t) => object(t.iter()),
        Item::ArrayOfTables(a) => a.iter().map(|t| object(t.iter())).collect(),
    }
}

fn object<'a>(entries: impl Iterator<Item = (&'a str, &'a Item)>) -> Value {
    Value::Object(
        entries
            .map(|(k, v)| (k.to_string(), json_of_item(v)))
            .collect::<Map<_, _>>(),
    )
}

fn json_of_value(v: &toml_edit::Value) -> Value {
    use toml_edit::Value as T;
    match v {
        T::String(s) => s.value().as_str().into(),
        T::Integer(n) => (*n.value()).into(),
        // JSON has no infinity: it stays as text, and the reader refuses it.
        T::Float(f) => Number::from_f64(*f.value())
            .map_or_else(|| Value::String(f.value().to_string()), Value::Number),
        T::Boolean(b) => (*b.value()).into(),
        T::Datetime(d) => d.value().to_string().into(),
        T::Array(a) => a.iter().map(json_of_value).collect(),
        T::InlineTable(t) => Value::Object(
            t.iter()
                .map(|(k, v)| (k.to_string(), json_of_value(v)))
                .collect(),
        ),
    }
}

/// TOML has no null: a null has no item.
fn item_of_json(v: &Value) -> Option<Item> {
    match v {
        Value::Object(map) => {
            let mut t = Table::new();
            for (k, v) in map {
                if let Some(item) = item_of_json(v) {
                    t.insert(k, item);
                }
            }
            Some(Item::Table(t))
        }
        Value::Array(list) if !list.is_empty() && list.iter().all(Value::is_object) => {
            let mut out = ArrayOfTables::new();
            for v in list {
                if let Some(Item::Table(t)) = item_of_json(v) {
                    out.push(t);
                }
            }
            Some(Item::ArrayOfTables(out))
        }
        v => value_of_json(v).map(Item::Value),
    }
}

fn value_of_json(v: &Value) -> Option<toml_edit::Value> {
    Some(match v {
        Value::Null => return None,
        Value::Bool(b) => (*b).into(),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.into(),
            None => n.as_f64()?.into(),
        },
        Value::String(s) => s.as_str().into(),
        Value::Array(list) => list
            .iter()
            .filter_map(value_of_json)
            .collect::<Array>()
            .into(),
        Value::Object(map) => map
            .iter()
            .filter_map(|(k, v)| Some((k.as_str(), value_of_json(v)?)))
            .collect::<InlineTable>()
            .into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn each_kind_of_value_goes_to_json_and_back() {
        let text = "# a note\nn = 3\nf = 1.25\nb = true\ns = \"a\"\nd = 2026-12-28\nlist = [\"22:00\", 5]\nempty = []\nin = { a = 1 }\n\n[t]\n\"user.name\" = \"Ada\"\n\n[t.deep]\nx = 1\n\n[[g]]\nname = \"one\"\nids = [\"a\"]\n\n[[g]]\nname = \"two\"\n";
        let v = values("x", text).unwrap();
        assert_eq!(
            Value::Object(v.clone()),
            json!({
                "x.n": 3, "x.f": 1.25, "x.b": true, "x.s": "a", "x.d": "2026-12-28",
                "x.list": ["22:00", 5], "x.empty": [], "x.in": {"a": 1},
                "x.t": {"user.name": "Ada", "deep": {"x": 1}},
                "x.g": [{"name": "one", "ids": ["a"]}, {"name": "two"}],
            })
        );
        let doc = document("x", &v);
        assert_eq!(of_document("x", &doc), v);
        // The text of the document parses to the same values.
        assert_eq!(values("x", &doc.to_string()).unwrap(), v);
        assert!(document("y", &v).is_empty());
    }

    #[test]
    fn a_text_that_does_not_parse_gives_one_line() {
        let e = values("x", "a = \n").unwrap_err();
        assert!(!e.is_empty() && !e.contains('\n'), "{e}");
    }
}
