use std::collections::BTreeMap;

use bytes::Bytes;
use bytes_str::BytesStr;
use itertools::Itertools;

use crate::{
    analyze::{
        types::{Ident, SymbolClass, SymbolKind},
        walk::{Scope, walk_symbols},
    },
    text::{PositionEncoding, PositionRange},
};

#[derive(Debug, Default)]
pub struct Locals {
    pub symbols: BTreeMap<Bytes, Vec<Symbol>>,
    pub definitions: BTreeMap<Bytes, Vec<Definition>>,
    /// Used to lookup idents inside of #define bodies. Sorted by position.
    pub non_root_symbols: Vec<(Symbol, Bytes)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Symbol {
    pub name: PositionRange,
    pub class: SymbolClass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Definition {
    pub name: PositionRange,
    pub scope: PositionRange,
    pub kind: SymbolKind,
}

pub fn analyze(tree: tree_sitter::Tree, source: &BytesStr, encoding: PositionEncoding) -> Locals {
    let mut locals = Locals::default();
    collect_symbols(tree, source, encoding, &mut locals);

    locals
}

impl Locals {
    pub fn definitions(&self, ident: &Ident) -> Vec<&Definition> {
        let Some(defs) = self.definitions.get(&ident.bytes) else {
            return Vec::new();
        };

        let class = ident.kind.class();
        defs.iter()
            .filter(|d| d.kind.class() == class && d.scope.contains(ident.range))
            .collect_vec()
    }
}

fn collect_symbols(
    tree: tree_sitter::Tree,
    source: &BytesStr,
    encoding: PositionEncoding,
    locals: &mut Locals,
) {
    let root_range = PositionRange::from_ts(tree.root_node().range(), source, encoding);

    walk_symbols(tree, source.clone().into_bytes(), |symbol, is_root_tree| {
        let name_range = PositionRange::from_ts(symbol.node.range(), source, encoding);
        let name = source.slice(symbol.node.byte_range()).into_bytes();

        if symbol.definition {
            let scope = if let Scope::Block(range) = symbol.scope {
                PositionRange::from_ts(range, source, encoding)
            } else {
                root_range
            };

            locals
                .definitions
                .entry(name.clone())
                .or_default()
                .push(Definition {
                    name: name_range,
                    scope,
                    kind: symbol.kind,
                });
        }

        let new_symbol = Symbol {
            name: name_range,
            class: symbol.kind.class(),
        };
        if !is_root_tree {
            locals.non_root_symbols.push((new_symbol, name.clone()));
        }
        locals.symbols.entry(name).or_default().push(new_symbol);
    });

    for defs in locals.definitions.values_mut() {
        defs.sort_by_key(|d| d.name);
    }
    for symbols in locals.symbols.values_mut() {
        symbols.sort_by_key(|s| s.name);
    }
    locals.non_root_symbols.sort_by_key(|(s, _)| s.name);
}
