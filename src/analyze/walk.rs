use std::iter;

use bytes::Bytes;
use either::Either;

use crate::analyze::{
    DECLARATION_KIND, ENUM_SPECIFIER_KIND, ENUMERATOR_KIND, ENUMERATOR_LIST_KIND, EQUALS_KIND,
    FIELD_DECLARATION_KIND, FIELD_DECLARATION_LIST_KIND, FIELD_IDENTIFIER_KIND,
    FUNCTION_DECLARATOR_KIND, FUNCTION_DEFINITION_KIND, IDENTIFIER_KIND, LEFT_BRACKET_KIND,
    PARAMETER_DECLARATION_KIND, PREPROC_ARG_KIND, PREPROC_DEF_KIND, PREPROC_FUNCTION_DEF_KIND,
    PREPROC_PARAMS_KIND, RIGHT_BRACKET_KIND, STATIC_KEYWORD_KIND, STRUCT_SPECIFIER_KIND,
    TYPE_DEFINITION_KIND, TYPE_IDENTIFIER_KIND, UNION_SPECIFIER_KIND, parse,
    types::{SymbolClass, SymbolKind},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Symbol<'a> {
    pub node: tree_sitter::Node<'a>,
    pub definition: bool,
    pub scope: Scope,
    pub kind: SymbolKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Global,
    File,
    Block(tree_sitter::Range),
}

#[derive(Debug, Clone, Copy)]
enum State<'a> {
    Start,
    VarDef,
    VarDefArraySize,
    FnDef {
        new_scope: tree_sitter::Range,
    },
    FnDefName {
        new_scope: tree_sitter::Range,
    },
    Macro,
    FunctionMacro {
        new_scope: tree_sitter::Range,
    },
    TypeDef {
        name: Option<tree_sitter::Node<'a>>,
        definition: bool,
        class: SymbolClass,
    },
    EnumVariantDef,
}

/// Iterates over the descendants of a node and their depths in pre-order,
/// skipping the node itself.
fn walk_preorder<'a>(
    node: tree_sitter::Node<'a>,
) -> impl Iterator<Item = (tree_sitter::Node<'a>, usize)> {
    let mut cursor = node.walk();
    let mut depth = 0;

    std::iter::from_fn(move || {
        if cursor.goto_first_child() {
            depth += 1;
            return Some((cursor.node(), depth));
        }

        loop {
            if cursor.goto_next_sibling() {
                return Some((cursor.node(), depth));
            }

            if cursor.goto_parent() {
                depth -= 1;
            } else {
                return None;
            }
        }
    })
}

fn walk_tree<'a>(
    node: tree_sitter::Node<'a>,
) -> impl Iterator<Item = Either<Symbol<'a>, tree_sitter::Range>> {
    let mut state = State::Start;
    let mut scope = Scope::Global;
    let mut stack = Vec::<(State, Scope, usize)>::new();

    let mut nodes = walk_preorder(node);
    let mut pending_node = None;
    iter::from_fn(move || {
        loop {
            if pending_node.is_none() {
                pending_node = nodes.next();
            }
            let (node, depth) = pending_node?;

            let kind = node.kind_id();
            let range = node.range();

            while let Some(&(next_state, next_scope, next_depth)) = stack.last()
                && next_depth >= depth
            {
                let last_state = state;
                state = next_state;
                scope = next_scope;
                stack.pop();

                if let State::TypeDef {
                    name: Some(name),
                    definition,
                    class,
                } = last_state
                {
                    return Some(Either::Left(Symbol {
                        node: name,
                        definition,
                        scope,
                        kind: class.into(),
                    }));
                }
            }

            pending_node = None;

            if let Scope::Block(r) = &scope
                && !range_contains(r, &range)
            {
                scope = Scope::Global;
            }

            match kind {
                IDENTIFIER_KIND => {
                    let symbol;
                    match state {
                        State::VarDef => {
                            symbol = Symbol {
                                node,
                                definition: true,
                                scope,
                                kind: SymbolKind::Variable,
                            };
                        }
                        State::FnDefName { new_scope } => {
                            symbol = Symbol {
                                node,
                                definition: true,
                                scope,
                                kind: SymbolKind::Function,
                            };

                            state = State::Start;
                            scope = Scope::Block(new_scope);
                        }
                        State::Macro => {
                            symbol = Symbol {
                                node,
                                definition: true,
                                scope,
                                kind: SymbolKind::Macro,
                            };
                        }
                        State::FunctionMacro { new_scope } => {
                            symbol = Symbol {
                                node,
                                definition: true,
                                scope,
                                kind: SymbolKind::FunctionMacro,
                            };

                            state = State::Start;
                            scope = Scope::Block(new_scope);
                        }
                        State::EnumVariantDef => {
                            symbol = Symbol {
                                node,
                                definition: true,
                                scope,
                                kind: SymbolKind::EnumVariant,
                            };
                        }
                        _ => {
                            symbol = Symbol {
                                node,
                                definition: false,
                                scope,
                                kind: SymbolKind::Unknown,
                            };
                        }
                    }

                    return Some(Either::Left(symbol));
                }
                PREPROC_ARG_KIND => {
                    let range = node.range();

                    return Some(Either::Right(range));
                }
                STATIC_KEYWORD_KIND => {
                    if scope == Scope::Global {
                        scope = Scope::File;
                    }
                }
                LEFT_BRACKET_KIND => {
                    if let State::VarDef = state {
                        state = State::VarDefArraySize;
                    }
                }
                RIGHT_BRACKET_KIND => {
                    if let State::VarDefArraySize = state {
                        state = State::VarDef;
                    }
                }
                EQUALS_KIND => {
                    match state {
                        State::VarDef | State::EnumVariantDef => {
                            // Pop this once we've left the init_declarator
                            stack.push((state, scope, depth - 1));
                            state = State::Start;
                        }
                        _ => {}
                    }
                }
                DECLARATION_KIND | PARAMETER_DECLARATION_KIND | FIELD_DECLARATION_KIND => {
                    stack.push((state, scope, depth));
                    state = State::VarDef;
                }
                ENUMERATOR_KIND => {
                    stack.push((state, scope, depth));
                    state = State::EnumVariantDef;
                }
                FUNCTION_DEFINITION_KIND => {
                    stack.push((state, scope, depth));
                    state = State::FnDef { new_scope: range };
                }
                FUNCTION_DECLARATOR_KIND => {
                    if let State::FnDef { new_scope } = state {
                        state = State::FnDefName { new_scope };
                    } else {
                        stack.push((state, scope, depth));
                        state = State::FnDefName { new_scope: range };
                    }
                }
                PREPROC_DEF_KIND => {
                    stack.push((state, scope, depth));
                    state = State::Macro;
                }
                PREPROC_FUNCTION_DEF_KIND => {
                    stack.push((state, scope, depth));
                    state = State::FunctionMacro { new_scope: range };
                }
                PREPROC_PARAMS_KIND => {
                    stack.push((State::Start, scope, depth));
                    state = State::VarDef;
                }
                FIELD_IDENTIFIER_KIND => {
                    let symbol = match state {
                        State::VarDef => Symbol {
                            node,
                            definition: true,
                            scope,
                            kind: SymbolKind::Field,
                        },
                        _ => Symbol {
                            node,
                            definition: false,
                            scope,
                            kind: SymbolKind::Field,
                        },
                    };

                    return Some(Either::Left(symbol));
                }
                TYPE_IDENTIFIER_KIND => match &mut state {
                    State::TypeDef { name, .. } => {
                        *name = Some(node);
                    }
                    _ => {
                        let symbol = Symbol {
                            node,
                            definition: false,
                            scope,
                            kind: SymbolKind::Type,
                        };

                        return Some(Either::Left(symbol));
                    }
                },
                TYPE_DEFINITION_KIND => {
                    stack.push((state, scope, depth));
                    state = State::TypeDef {
                        name: None,
                        definition: true,
                        class: SymbolClass::Type,
                    };
                }
                ENUM_SPECIFIER_KIND => {
                    stack.push((state, scope, depth));
                    state = State::TypeDef {
                        name: None,
                        definition: false,
                        class: SymbolClass::Enum,
                    };
                }
                STRUCT_SPECIFIER_KIND => {
                    stack.push((state, scope, depth));
                    state = State::TypeDef {
                        name: None,
                        definition: false,
                        class: SymbolClass::Struct,
                    };
                }
                UNION_SPECIFIER_KIND => {
                    stack.push((state, scope, depth));
                    state = State::TypeDef {
                        name: None,
                        definition: false,
                        class: SymbolClass::Union,
                    };
                }
                FIELD_DECLARATION_LIST_KIND | ENUMERATOR_LIST_KIND => {
                    if let State::TypeDef { definition, .. } = &mut state {
                        *definition = true;
                    }
                }
                _ => {}
            }
        }
    })
}

fn range_contains(lhs: &tree_sitter::Range, rhs: &tree_sitter::Range) -> bool {
    lhs.start_byte <= rhs.start_byte && rhs.end_byte <= lhs.end_byte
}

pub fn walk_symbols(
    tree: tree_sitter::Tree,
    source: Bytes,
    mut func: impl FnMut(Symbol, bool) -> (),
) {
    let mut stack = vec![(tree, 0, tree_sitter::Point::default())];

    while let Some((tree, offset_bytes, offset_point)) = stack.pop() {
        let is_root_tree = offset_bytes == 0;
        for result in walk_tree(tree.root_node_with_offset(offset_bytes, offset_point)) {
            match result {
                Either::Left(symbol) => {
                    func(symbol, is_root_tree);
                }
                Either::Right(range) => {
                    if range.start_byte >= range.end_byte {
                        continue;
                    }
                    let inner_source = &source[range.start_byte..range.end_byte];
                    match parse(&inner_source, None) {
                        Ok(inner_tree) => {
                            stack.push((inner_tree, range.start_byte, range.start_point));
                        }
                        Err(err) => {
                            tracing::info!("Error parsing macro contents: {err}");
                        }
                    }
                }
            }
        }
    }
}
