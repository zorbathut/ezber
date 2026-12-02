//! The front end's copy of the IPC contract, generated from the DTOs and the command list in `ipc` into `app/src/generated/`: `ipc.ts` (every type, and the command table mapping each command to its request and response types) and `schemas.json` (the JSON Schema of each command's response and of `ErrorReport`, which the front end checks every response against). The files are checked in; `generated_files_are_current` fails when they are stale, and rewrites them when `SHUHARI_GENERATE` is set.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde_json::{Map, Value};
use ts_rs::{Config, TS, TypeVisitor};

use crate::dto::ErrorReport;

/// How one Rust type appears to the front end.
pub struct TypeGen {
    ts_name: fn(&Config) -> String,
    ts_collect: fn(&Config, &mut BTreeMap<String, String>),
    schema: fn() -> Value,
}

pub fn type_gen<T: TS + JsonSchema + 'static>() -> TypeGen {
    TypeGen {
        ts_name: T::name,
        ts_collect: ts_collect::<T>,
        schema: schema_of::<T>,
    }
}

/// One command: its name, its request type (`()` for a command that takes none) and its response type.
pub struct CommandSpec {
    pub name: &'static str,
    pub request: TypeGen,
    pub response: TypeGen,
}

impl CommandSpec {
    pub fn request<Request: TS + JsonSchema + 'static, Response: TS + JsonSchema + 'static>(
        name: &'static str,
    ) -> CommandSpec {
        CommandSpec {
            name,
            request: type_gen::<Request>(),
            response: type_gen::<Response>(),
        }
    }
}

struct TsCollect<'a> {
    cfg: &'a Config,
    decls: &'a mut BTreeMap<String, String>,
}

impl TypeVisitor for TsCollect<'_> {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        ts_collect::<T>(self.cfg, self.decls);
        // A container (`Vec<T>`, `Option<T>`) has no declaration of its own; what it holds may.
        T::visit_generics(self);
    }
}

/// Adds the exported declaration of `T`, with its documentation, (if it has one: derived types do, built-in ones do not) and of everything it refers to.
fn ts_collect<T: TS + 'static + ?Sized>(cfg: &Config, decls: &mut BTreeMap<String, String>) {
    if T::output_path().is_none() {
        return;
    }
    let name = T::ident(cfg);
    if decls.contains_key(&name) {
        return;
    }
    decls.insert(
        name,
        format!("{}export {}", T::docs().unwrap_or_default(), T::decl(cfg)),
    );
    T::visit_dependencies(&mut TsCollect { cfg, decls });
}

/// The schema of `T` as it is serialised, with `null` removed from every optional property: the DTOs leave an absent value out rather than writing `null` (see `dto`), so a `null` there is malformed.
fn schema_of<T: JsonSchema>() -> Value {
    let mut schema = SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value();
    schema_optional_not_null(&mut schema);
    schema
}

fn schema_is_null(schema: &Value) -> bool {
    schema.get("type").and_then(Value::as_str) == Some("null")
}

/// The schema of an optional property without its `null` alternative.
fn schema_null_removed(schema: &mut Value) {
    let Some(object) = schema.as_object_mut() else {
        return;
    };
    if let Some(Value::Array(types)) = object.get_mut("type") {
        types.retain(|kind| kind.as_str() != Some("null"));
        if let [single] = types.as_slice() {
            let single = single.clone();
            object.insert("type".to_string(), single);
        }
    }
    if let Some(Value::Array(alternatives)) = object.get("anyOf") {
        let kept: Vec<Value> = alternatives
            .iter()
            .filter(|alternative| !schema_is_null(alternative))
            .cloned()
            .collect();
        if let [single] = kept.as_slice() {
            let Value::Object(single) = single.clone() else {
                return;
            };
            object.remove("anyOf");
            for (key, value) in single {
                object.insert(key, value);
            }
        } else {
            object.insert("anyOf".to_string(), Value::Array(kept));
        }
    }
}

fn schema_optional_not_null(schema: &mut Value) {
    match schema {
        Value::Object(object) => {
            let required: Vec<String> = object
                .get("required")
                .and_then(Value::as_array)
                .map(|names| {
                    names
                        .iter()
                        .filter_map(|name| name.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            if let Some(Value::Object(properties)) = object.get_mut("properties") {
                for (name, property) in properties.iter_mut() {
                    if !required.contains(name) {
                        schema_null_removed(property);
                    }
                }
            }
            for value in object.values_mut() {
                schema_optional_not_null(value);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(schema_optional_not_null),
        _ => {}
    }
}

const GENERATED_HEADER: &str = "// Generated from the Rust DTOs in app/src-tauri (src/generate.rs); do not edit. Regenerate with `SHUHARI_GENERATE=1 cargo test -p shuhari-app generated`.\n";

/// The generated files, by name within `app/src/generated/`, for `specs`.
pub fn generated(specs: &[CommandSpec]) -> Vec<(&'static str, String)> {
    let cfg = Config::new().with_large_int("number");
    let mut decls = BTreeMap::new();
    ts_collect::<ErrorReport>(&cfg, &mut decls);
    for spec in specs {
        (spec.request.ts_collect)(&cfg, &mut decls);
        (spec.response.ts_collect)(&cfg, &mut decls);
    }
    let mut ts = String::from(GENERATED_HEADER);
    for decl in decls.values() {
        ts.push_str(&format!("\n{decl}\n"));
    }
    ts.push_str("\n/** Every command, with the type of its `request` argument (null for one that takes none) and of its response. */\nexport type Commands = {\n");
    for spec in specs {
        let request = (spec.request.ts_name)(&cfg);
        ts.push_str(&format!(
            "  {}: {{ request: {request}; response: {} }};\n",
            spec.name,
            (spec.response.ts_name)(&cfg)
        ));
    }
    ts.push_str("};\n\nexport type CommandName = keyof Commands;\n\nexport const COMMAND_NAMES: readonly CommandName[] = [\n");
    for spec in specs {
        ts.push_str(&format!("  \"{}\",\n", spec.name));
    }
    ts.push_str("];\n");

    let mut responses = Map::new();
    for spec in specs {
        responses.insert(spec.name.to_string(), (spec.response.schema)());
    }
    let mut schemas = Map::new();
    schemas.insert("error".to_string(), schema_of::<ErrorReport>());
    schemas.insert("responses".to_string(), Value::Object(responses));
    let mut json =
        serde_json::to_string_pretty(&Value::Object(schemas)).expect("a JSON value serialises");
    json.push('\n');
    vec![("ipc.ts", ts), ("schemas.json", json)]
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn generated_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../src/generated")
    }

    #[test]
    fn generated_files_are_current() {
        let write = std::env::var_os("SHUHARI_GENERATE").is_some();
        for (name, contents) in generated(&crate::ipc::command_specs()) {
            let path = generated_dir().join(name);
            if write {
                std::fs::write(&path, &contents)
                    .unwrap_or_else(|error| panic!("writing {}: {error}", path.display()));
                continue;
            }
            let found = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(
                found == contents,
                "{} is stale: regenerate it with `SHUHARI_GENERATE=1 cargo test -p shuhari-app generated`",
                path.display()
            );
        }
    }

    #[test]
    fn optional_properties_lose_their_null_and_required_ones_keep_it() {
        let mut schema = serde_json::json!({
            "type": "object",
            "properties": {
                "a": {"type": ["integer", "null"]},
                "b": {"anyOf": [{"$ref": "#/$defs/X"}, {"type": "null"}], "description": "d"},
                "c": {"type": ["integer", "null"]},
            },
            "required": ["c"],
        });
        schema_optional_not_null(&mut schema);
        assert_eq!(
            schema["properties"]["a"],
            serde_json::json!({"type": "integer"})
        );
        assert_eq!(
            schema["properties"]["b"],
            serde_json::json!({"$ref": "#/$defs/X", "description": "d"})
        );
        assert_eq!(
            schema["properties"]["c"],
            serde_json::json!({"type": ["integer", "null"]})
        );
    }

    #[test]
    fn every_command_name_is_distinct_and_snake_case() {
        let specs = crate::ipc::command_specs();
        let mut names: Vec<&str> = specs.iter().map(|spec| spec.name).collect();
        assert!(
            names
                .iter()
                .all(|name| name.chars().all(|c| c.is_ascii_lowercase() || c == '_')),
            "{names:?}"
        );
        names.sort();
        names.dedup();
        assert_eq!(names.len(), specs.len());
    }
}
