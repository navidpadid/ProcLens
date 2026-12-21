use crate::collector::Snapshot;
use crate::render::Section;
use crate::scope;
use serde_json::{Map, Value};
use std::io::{self, Write};

pub const SCHEMA_VERSION: u32 = 1;

fn selected(sections: &[Section], section: Section) -> bool {
    sections.is_empty() || sections.contains(&Section::All) || sections.contains(&section)
}

fn insert_scope(value: &mut Value, scope: &str) {
    if let Some(object) = value.as_object_mut() {
        object.insert("scope".to_string(), Value::String(scope.to_string()));
    }
}

pub fn snapshot_value(
    snapshot: &Snapshot,
    sections: &[Section],
) -> Result<Value, serde_json::Error> {
    let value = serde_json::to_value(snapshot)?;
    let mut source = value.as_object().cloned().unwrap_or_default();
    let mut root = Map::new();

    root.insert("schema_version".to_string(), Value::from(SCHEMA_VERSION));
    for key in ["pid", "view", "captured_at", "capture_finished_at", "extended"] {
        if let Some(value) = source.remove(key) {
            root.insert(key.to_string(), value);
        }
    }

    if selected(sections, Section::Process) {
        if let Some(mut value) = source.remove("basic") {
            insert_scope(&mut value, scope::PROCESS);
            root.insert("process".to_string(), value);
        }
        if let Some(mut value) = source.remove("process_extra") {
            insert_scope(&mut value, scope::PROCESS);
            root.insert("process_extra".to_string(), value);
        }
        if let Some(mut value) = source.remove("fd_inventory") {
            insert_scope(&mut value, scope::PROCESS);
            root.insert("fd_inventory".to_string(), value);
        }
    }

    if selected(sections, Section::Memory) {
        let mut memory = Map::new();
        if let Some(value) = source.remove("memory_pressure") {
            memory.insert("pressure".to_string(), value);
        }
        if let Some(value) = source.remove("memory_layout") {
            memory.insert("layout".to_string(), value);
        }
        memory.insert("scope".to_string(), Value::String(scope::PROCESS.to_string()));
        root.insert("memory".to_string(), Value::Object(memory));
    }

    if selected(sections, Section::Network) {
        let mut network = Map::new();
        if let Some(value) = source.remove("network_brief") {
            network.insert("summary".to_string(), value);
        }
        if let Some(value) = source.remove("sockets") {
            network.insert("sockets".to_string(), value);
        }
        network.insert("scope".to_string(), Value::String(scope::NETWORK_NAMESPACE.to_string()));
        root.insert("network".to_string(), Value::Object(network));
    }

    if selected(sections, Section::Io) {
        if let Some(mut value) = source.remove("io_stats") {
            insert_scope(&mut value, scope::PROCESS);
            root.insert("io".to_string(), value);
        }
    }

    if selected(sections, Section::Threads) {
        let mut threads = Map::new();
        if let Some(value) = source.remove("thread_count") {
            threads.insert("count".to_string(), value);
        }
        if let Some(value) = source.remove("threads") {
            threads.insert("items".to_string(), value);
        }
        if let Some(value) = source.remove("threads_truncated") {
            threads.insert("truncated".to_string(), value);
        }
        threads.insert("scope".to_string(), Value::String(scope::PROCESS.to_string()));
        root.insert("threads".to_string(), Value::Object(threads));
    }

    if selected(sections, Section::Cgroup) {
        if let Some(mut value) = source.remove("cgroup") {
            insert_scope(&mut value, scope::CGROUP);
            root.insert("cgroup".to_string(), value);
        }
    }

    if sections.is_empty() || sections.contains(&Section::All) {
        if let Some(mut value) = source.remove("system") {
            insert_scope(&mut value, scope::HOST);
            root.insert("system".to_string(), value);
        }
    }

    Ok(Value::Object(root))
}

pub fn print_snapshot(snapshot: &Snapshot, sections: &[Section]) -> Result<(), serde_json::Error> {
    let value = snapshot_value(snapshot, sections)?;
    let stdout = io::stdout();
    let mut output = io::BufWriter::new(stdout.lock());
    serde_json::to_writer_pretty(&mut output, &value)?;
    let _ = output.write_all(b"\n");
    let _ = output.flush();
    Ok(())
}
