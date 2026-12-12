//! Navigation is derived from the buffer, including unsaved edits. No macro expansion is run.
use std::collections::BTreeMap;
use syn::{Attribute, Fields, Ident, ImplItem, Item, Meta};

#[derive(Default)]
pub(super) struct Outline {
    pub groups: BTreeMap<&'static str, Vec<Symbol>>,
}

pub(super) struct Symbol {
    pub name: String,
    pub detail: String,
    pub line: usize,
}

fn attribute<'a>(attrs: &'a [Attribute], name: &str) -> Option<&'a Attribute> {
    attrs.iter().find(|attr| {
        let path = &attr.path().segments;
        attr.path().is_ident(name)
            || path.len() == 2 && path[0].ident == "phoxal" && path[1].ident == name
    })
}

impl Outline {
    pub fn read(text: &str) -> Self {
        let mut outline = Self::default();
        if let Ok(file) = syn::parse_file(text) {
            outline.items(&file.items);
        }
        outline
    }

    pub fn manifest(text: &str) -> Self {
        let mut outline = Self::default();
        let Ok(doc) = toml_edit::Document::parse(text) else {
            return outline;
        };
        for (section, group) in [
            ("dependencies", "Dependencies"),
            ("dev-dependencies", "Dev dependencies"),
            ("build-dependencies", "Build dependencies"),
        ] {
            let Some(deps) = doc.get(section).and_then(toml_edit::Item::as_table) else {
                continue;
            };
            for (name, value) in deps.iter() {
                let Some(span) = deps.key(name).and_then(|key| key.span()) else {
                    continue;
                };
                outline.groups.entry(group).or_default().push(Symbol {
                    name: name.into(),
                    detail: value.to_string().trim().to_owned(),
                    line: text[..span.start].bytes().filter(|b| *b == b'\n').count() + 1,
                });
            }
        }
        outline
    }

    fn add(&mut self, group: &'static str, ident: &Ident, mut detail: String, attrs: &[Attribute]) {
        for attr in attrs {
            if attr.path().is_ident("doc")
                && let Meta::NameValue(value) = &attr.meta
                && let syn::Expr::Lit(expr) = &value.value
                && let syn::Lit::Str(doc) = &expr.lit
            {
                if !detail.is_empty() {
                    detail.push('\n');
                }
                detail.push_str(doc.value().trim());
            }
        }
        self.groups.entry(group).or_default().push(Symbol {
            name: ident.to_string(),
            detail,
            line: ident.span().start().line,
        });
    }

    fn items(&mut self, items: &[Item]) {
        for item in items {
            match item {
                Item::Mod(module) => {
                    if let Some((_, items)) = &module.content {
                        self.items(items);
                    }
                }
                Item::Enum(item) if attribute(&item.attrs, "payload").is_some() => {
                    self.add("Payloads", &item.ident, String::new(), &item.attrs)
                }
                Item::Struct(item) => {
                    if attribute(&item.attrs, "payload").is_some() {
                        self.add("Payloads", &item.ident, String::new(), &item.attrs);
                    }
                    let group = if attribute(&item.attrs, "ports").is_some() {
                        "Ports"
                    } else if attribute(&item.attrs, "settings").is_some()
                        || attribute(&item.attrs, "configuration").is_some()
                    {
                        "Settings"
                    } else {
                        continue;
                    };
                    if let Fields::Named(fields) = &item.fields {
                        for field in &fields.named {
                            if let Some(ident) = &field.ident {
                                use quote::ToTokens as _;
                                let mut detail = field
                                    .ty
                                    .to_token_stream()
                                    .to_string()
                                    .replace(" < ", "<")
                                    .replace(" >", ">")
                                    .replace(" :: ", "::")
                                    .replace(" ,", ",");
                                for attr in &field.attrs {
                                    if let Meta::List(list) = &attr.meta
                                        && let Some(key) = list.path.get_ident()
                                        && matches!(
                                            key.to_string().as_str(),
                                            "setting" | "initial" | "range"
                                        )
                                    {
                                        detail.push_str(&format!(
                                            "\n{key} {}",
                                            list.tokens
                                                .to_string()
                                                .replace(" :: ", "::")
                                                .replace(" ,", ",")
                                        ));
                                    }
                                }
                                self.add(group, ident, detail, &field.attrs);
                            }
                        }
                    }
                }
                Item::Impl(item) => {
                    for member in &item.items {
                        let ImplItem::Fn(method) = member else {
                            continue;
                        };
                        if let Some(attr) = attribute(&method.attrs, "on")
                            .or_else(|| attribute(&method.attrs, "step"))
                            && let Meta::List(list) = &attr.meta
                        {
                            self.add(
                                "Callbacks",
                                &method.sig.ident,
                                list.tokens.to_string(),
                                &method.attrs,
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }
}
