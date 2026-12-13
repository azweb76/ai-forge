//! A read of `factory.yaml` → `blueprint` (spec §5.3) as scopes, stages, edges and gates.
//!
//! The reader is lenient: a part that does not have the schema's shape is skipped, because the
//! schema check reports it. Map order is file order, which is workflow order.

use crate::yaml::escape_pointer;
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Debug, Clone)]
pub struct Blueprint {
    /// The worker that drives the root scope.
    pub worker: String,
    /// Scope 0 is the root.
    pub scopes: Vec<Scope>,
    pub stages: Vec<Stage>,
}

#[derive(Debug, Clone)]
pub struct Scope {
    /// The nested stage that owns this scope, or `None` for the root.
    pub owner: Option<usize>,
    /// Pointer to the mapping that holds `start` and `stages`.
    pub pointer: String,
    pub worker: String,
    pub start: Vec<Edge>,
    pub stages: Vec<usize>,
    /// 0 for the root scope.
    pub depth: usize,
}

#[derive(Debug, Clone)]
pub struct Edge {
    pub target: String,
    pub when: Option<String>,
    pub pointer: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prompt {
    Inline,
    File { path: String, pointer: String },
}

#[derive(Debug, Clone)]
pub struct Gate {
    pub name: String,
    pub pointer: String,
    pub when: Option<String>,
    pub prompt: String,
    pub outputs: String,
}

#[derive(Debug, Clone)]
pub struct Stage {
    pub name: String,
    pub pointer: String,
    /// The scope this stage sits in.
    pub scope: usize,
    pub worker: String,
    pub to: Vec<Edge>,
    pub gates: Vec<Gate>,
    pub prompt: Option<Prompt>,
    /// The scope this stage opens, for a nested stage.
    pub inner: Option<usize>,
}

impl Blueprint {
    /// The plan of a factory with no blueprint: one root scope that the foreman drives alone,
    /// with no stages. A run of it is one `solo` visit of the foreman.
    pub fn foreman_only(foreman: &str) -> Blueprint {
        Blueprint {
            worker: foreman.to_string(),
            scopes: vec![Scope {
                owner: None,
                pointer: "/blueprint".into(),
                worker: foreman.to_string(),
                start: Vec::new(),
                stages: Vec::new(),
                depth: 0,
            }],
            stages: Vec::new(),
        }
    }

    pub fn read(factory: &Value) -> Option<Blueprint> {
        let bp = factory.get("blueprint")?.as_object()?;
        let worker = bp.get("worker").and_then(Value::as_str).unwrap_or("").to_string();
        let mut out = Blueprint {
            worker: worker.clone(),
            scopes: Vec::new(),
            stages: Vec::new(),
        };
        out.read_scope(factory.get("blueprint")?, "/blueprint", worker, None, 0);
        Some(out)
    }

    fn read_scope(&mut self, node: &Value, pointer: &str, worker: String, owner: Option<usize>, depth: usize) {
        let index = self.scopes.len();
        self.scopes.push(Scope {
            owner,
            pointer: pointer.to_string(),
            worker: worker.clone(),
            start: node
                .get("start")
                .and_then(|s| s.get("to"))
                .map(|to| edges(to, &format!("{pointer}/start/to")))
                .unwrap_or_default(),
            stages: Vec::new(),
            depth,
        });
        let Some(stages) = node.get("stages").and_then(Value::as_object) else {
            return;
        };
        for (name, stage) in stages {
            let Some(obj) = stage.as_object() else { continue };
            let sp = format!("{pointer}/stages/{}", escape_pointer(name));
            let stage_worker = obj.get("worker").and_then(Value::as_str).unwrap_or("").to_string();
            let prompt = match obj.get("prompt") {
                Some(Value::String(_)) => Some(Prompt::Inline),
                Some(Value::Object(p)) => p.get("file").and_then(Value::as_str).map(|f| Prompt::File {
                    path: f.to_string(),
                    pointer: format!("{sp}/prompt/file"),
                }),
                _ => None,
            };
            let gates = obj
                .get("gates")
                .and_then(Value::as_object)
                .map(|g| {
                    g.iter()
                        .map(|(gname, gate)| Gate {
                            name: gname.clone(),
                            pointer: format!("{sp}/gates/{}", escape_pointer(gname)),
                            when: gate.get("when").and_then(Value::as_str).map(str::to_string),
                            prompt: gate.get("prompt").and_then(Value::as_str).unwrap_or("").to_string(),
                            outputs: gate.get("outputs").and_then(Value::as_str).unwrap_or("").to_string(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let si = self.stages.len();
            self.stages.push(Stage {
                name: name.clone(),
                pointer: sp.clone(),
                scope: index,
                worker: stage_worker.clone(),
                to: obj
                    .get("to")
                    .map(|to| edges(to, &format!("{sp}/to")))
                    .unwrap_or_default(),
                gates,
                prompt,
                inner: None,
            });
            self.scopes[index].stages.push(si);
            if obj.contains_key("start") || obj.contains_key("stages") {
                let inner = self.scopes.len();
                self.stages[si].inner = Some(inner);
                self.read_scope(stage, &sp, stage_worker, Some(si), depth + 1);
            }
        }
    }

    pub fn stage(&self, name: &str) -> Option<&Stage> {
        self.stages.iter().find(|s| s.name == name)
    }

    /// The stages a run that starts at `from` can visit, and the scopes it can route in: edges,
    /// the `start` of each nested stage's scope, and, when a scope finishes, its owner's edges.
    pub fn reachable(&self, from: &str) -> (BTreeSet<usize>, BTreeSet<usize>) {
        let mut stages = BTreeSet::new();
        let mut scopes = BTreeSet::new();
        let mut todo: Vec<String> = vec![from.to_string()];
        while let Some(name) = todo.pop() {
            let Some(i) = self.stages.iter().position(|s| s.name == name) else {
                continue;
            };
            if !stages.insert(i) {
                continue;
            }
            let st = &self.stages[i];
            todo.extend(st.to.iter().map(|e| e.target.clone()));
            if let Some(inner) = st.inner {
                scopes.insert(inner);
                todo.extend(self.scopes[inner].start.iter().map(|e| e.target.clone()));
            }
            // Routing in this stage's scope, and its owner's edges once the scope finishes.
            let mut scope = st.scope;
            loop {
                scopes.insert(scope);
                match self.scopes[scope].owner {
                    Some(o) => {
                        todo.extend(self.stages[o].to.iter().map(|e| e.target.clone()));
                        scope = self.stages[o].scope;
                    }
                    None => break,
                }
            }
        }
        (stages, scopes)
    }

    /// The name a scope is known by: `blueprint` for the root, else its stage's name.
    pub fn scope_name(&self, scope: usize) -> &str {
        match self.scopes[scope].owner {
            None => "blueprint",
            Some(s) => &self.stages[s].name,
        }
    }
}

/// Reads `to` or `start.to`: one stage name, or a list of `{ stage, when }`.
fn edges(to: &Value, pointer: &str) -> Vec<Edge> {
    match to {
        Value::String(s) => vec![Edge {
            target: s.clone(),
            when: None,
            pointer: pointer.to_string(),
        }],
        Value::Array(items) => items
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                Some(Edge {
                    target: e.get("stage")?.as_str()?.to_string(),
                    when: e.get("when").and_then(Value::as_str).map(str::to_string),
                    pointer: format!("{pointer}/{i}/stage"),
                })
            })
            .collect(),
        _ => Vec::new(),
    }
}
