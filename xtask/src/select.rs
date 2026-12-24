//! Narrows the protocol to the domains rado uses, to keep the crate quick to compile.

use std::collections::HashSet;

use crate::schema::{Domain, Prop};

/// Keeps the `wanted` domains whole. Of the others, keeps only the types that the wanted domains
/// refer to, directly or through other types. Fails if a wanted domain does not exist.
pub fn select(domains: Vec<Domain>, wanted: &[&str]) -> Result<Vec<Domain>, String> {
    if let Some(missing) = wanted
        .iter()
        .find(|w| !domains.iter().any(|d| d.domain == **w))
    {
        return Err(format!("the protocol has no domain '{missing}'"));
    }

    let mut pending = Vec::new();
    for domain in domains.iter().filter(|d| wanted.contains(&&*d.domain)) {
        let commands = domain
            .commands
            .iter()
            .flat_map(|c| c.parameters.iter().chain(&c.returns));
        let events = domain.events.iter().flat_map(|e| &e.parameters);
        let types = domain.types.iter().flat_map(type_props);
        for prop in commands.chain(events).chain(types) {
            collect_refs(&domain.domain, prop, &mut pending);
        }
    }
    let mut needed = HashSet::new();
    while let Some(name) = pending.pop() {
        if !needed.insert(name.clone()) {
            continue;
        }
        let def = domains.iter().find_map(|d| {
            let id = name.strip_prefix(&d.domain)?.strip_prefix('.')?;
            Some((d, d.types.iter().find(|t| t.id == id)?))
        });
        let (domain, def) = def.ok_or_else(|| format!("the protocol has no type '{name}'"))?;
        for prop in type_props(def) {
            collect_refs(&domain.domain, prop, &mut pending);
        }
    }

    Ok(domains
        .into_iter()
        .filter_map(|mut d| {
            if wanted.contains(&&*d.domain) {
                return Some(d);
            }
            d.commands.clear();
            d.events.clear();
            d.types
                .retain(|t| needed.contains(&format!("{}.{}", d.domain, t.id)));
            (!d.types.is_empty()).then_some(d)
        })
        .collect())
}

fn type_props(def: &crate::schema::TypeDef) -> impl Iterator<Item = &Prop> {
    def.properties.iter().flatten().chain(def.items.as_deref())
}

/// Adds the qualified name of every type `prop` refers to.
fn collect_refs(domain: &str, prop: &Prop, out: &mut Vec<String>) {
    if let Some(reference) = &prop.reference {
        out.push(if reference.contains('.') {
            reference.clone()
        } else {
            format!("{domain}.{reference}")
        });
    }
    if let Some(items) = &prop.items {
        collect_refs(domain, items, out);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::schema::Protocol;

    fn domains() -> Vec<Domain> {
        let protocol: Protocol = serde_json::from_value(json!({ "domains": [
            { "domain": "Page", "commands": [ { "name": "search", "returns": [
                { "name": "found", "type": "array", "items": { "$ref": "Debugger.Match" } } ] } ] },
            { "domain": "Debugger",
              "commands": [ { "name": "pause" } ],
              "events": [ { "name": "paused" } ],
              "types": [
                { "id": "Match", "type": "object",
                  "properties": [ { "name": "at", "$ref": "Location" } ] },
                { "id": "Location", "type": "object", "properties": [] },
                { "id": "Unused", "type": "string" } ] },
            { "domain": "Cast", "types": [ { "id": "Sink", "type": "string" } ] }
        ]}))
        .unwrap();
        protocol.domains
    }

    #[test]
    fn other_domains_keep_only_the_types_that_are_needed() {
        let selected = select(domains(), &["Page"]).unwrap();
        let names: Vec<_> = selected.iter().map(|d| d.domain.as_str()).collect();
        assert_eq!(names, ["Page", "Debugger"]);
        assert_eq!(selected[0].commands.len(), 1);
        let debugger = &selected[1];
        assert!(debugger.commands.is_empty() && debugger.events.is_empty());
        let types: Vec<_> = debugger.types.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(types, ["Match", "Location"]);
    }

    #[test]
    fn an_unknown_domain_is_an_error() {
        let error = select(domains(), &["Pgae"]).unwrap_err();
        assert!(error.contains("Pgae"));
    }
}
