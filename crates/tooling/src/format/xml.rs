//! Bounded inert XML syntax, without filesystem or execution access.
//!
//! This is not another semantic model or project loader. Unknown vocabulary stays in the
//! original source. Typed lowering must authorize future edits; there is no save/serialize API.
use super::{Diagnostic, MAX_BYTES};
use alloc::{string::String, sync::Arc, vec::Vec};
use core::ops::Range;
use xmlparser::{ElementEnd, Reference, StrSpan, Stream, Token, Tokenizer, XmlCharExt};

pub const MAX_ELEMENTS: usize = 16_384;
pub const MAX_DEPTH: usize = 128;
pub const MAX_ATTRIBUTES: usize = 65_536;
pub const MAX_ATTRIBUTES_PER_ELEMENT: usize = 64;
pub const MAX_TEXTS: usize = 16_384;
pub const MAX_TOKENS: usize = 131_072;

/// Immutable original source and structural spans for one XML revision.
#[derive(Clone, Debug)]
pub struct Syntax {
    source: Arc<str>,
    elements: Vec<Element>,
    texts: Vec<Text>,
}
#[derive(Clone, Debug)]
pub struct Element {
    name: String,
    parent: Option<usize>,
    attributes: Vec<Attribute>,
    span: Range<usize>,
    opening_span: Range<usize>,
}
#[derive(Clone, Debug)]
pub struct Attribute {
    name: String,
    value: String,
    span: Range<usize>,
    value_span: Range<usize>,
}
#[derive(Clone, Debug)]
pub struct Text {
    parent: usize,
    value: String,
    span: Range<usize>,
}

impl Syntax {
    pub fn diagnostic(&self, element: usize, message: impl AsRef<str>) -> Diagnostic {
        error(
            self.source(),
            self.elements.get(element).map_or(0, |e| e.span.start),
            message.as_ref(),
        )
    }
    /// Apply one checked batch against this exact source revision. Spans must not overlap.
    pub fn edit(&self, edits: &[(Range<usize>, String)]) -> Result<Self, Diagnostic> {
        let mut edits = edits.iter().collect::<Vec<_>>();
        edits.sort_by_key(|(span, _)| (span.start, span.end));
        let mut end = 0;
        for (span, _) in &edits {
            if span.start < end
                || span.start > span.end
                || span.end > self.source.len()
                || !self.source.is_char_boundary(span.start)
                || !self.source.is_char_boundary(span.end)
            {
                return Err(self.diagnostic(0, "Source edits overlap or have invalid byte spans"));
            }
            end = span.end;
        }
        let mut source = String::from(self.source());
        for (span, replacement) in edits.into_iter().rev() {
            source.replace_range(span.clone(), replacement);
        }
        Self::parse(&source)
    }
    pub fn set_attribute(
        &self,
        element: usize,
        name: &str,
        value: &str,
    ) -> Result<Self, Diagnostic> {
        if name.is_empty()
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        {
            return Err(self.diagnostic(element, "Invalid attribute name"));
        }
        let e = self
            .elements
            .get(element)
            .ok_or_else(|| self.diagnostic(element, "Object was deleted"))?;
        let replacement = escape(value);
        let edit = if let Some(attribute) = e.attribute(name) {
            (attribute.value_span(), replacement)
        } else {
            let opening = &self.source[e.opening_span()];
            let at = e.opening_span.end - if opening.ends_with("/>") { 2 } else { 1 };
            (at..at, alloc::format!(" {name}=\"{replacement}\""))
        };
        self.edit(&[edit])
    }
    pub fn append_child(&self, element: usize, child: &str) -> Result<Self, Diagnostic> {
        let e = self
            .elements
            .get(element)
            .ok_or_else(|| self.diagnostic(element, "Object was deleted"))?;
        let source = &self.source[e.span()];
        if source.ends_with("/>") {
            let at = e.span.end - 2;
            self.edit(&[(
                at..e.span.end,
                alloc::format!(">\n{child}\n</{}>", e.name()),
            )])
        } else {
            let at = e.span.start
                + source
                    .rfind("</")
                    .ok_or_else(|| self.diagnostic(element, "Missing closing element"))?;
            self.edit(&[(at..at, alloc::format!("\n{child}\n"))])
        }
    }
    pub fn remove_element(&self, element: usize) -> Result<Self, Diagnostic> {
        if element == 0 {
            return Err(self.diagnostic(0, "Cannot remove the document root"));
        }
        let e = self
            .elements
            .get(element)
            .ok_or_else(|| self.diagnostic(element, "Object was deleted"))?;
        self.edit(&[(e.span(), String::new())])
    }
    pub fn parse(source: &str) -> Result<Self, Diagnostic> {
        if source.len() > MAX_BYTES {
            return Err(error(source, 0, "XML source exceeds its 8 MiB byte budget"));
        }
        let mut elements: Vec<Element> = Vec::new();
        let mut texts = Vec::new();
        let mut stack = Vec::new();
        let mut pending = None;
        let mut attributes = 0;
        for (count, token) in Tokenizer::from(source).enumerate() {
            let token = token.map_err(|e| Diagnostic {
                message: alloc::format!("Invalid XML: {e}"),
                line: e.pos().row as usize,
                column: e.pos().col as usize,
            })?;
            let at = token.span().start();
            if count >= MAX_TOKENS {
                return Err(error(source, at, "XML exceeds its token budget"));
            }
            match token {
                Token::Declaration {
                    version, encoding, ..
                } => {
                    if version.as_str() != "1.0"
                        || encoding.is_some_and(|s| !s.as_str().eq_ignore_ascii_case("UTF-8"))
                    {
                        return Err(error(
                            source,
                            at,
                            "XML requires version 1.0 and UTF-8 encoding",
                        ));
                    }
                }
                Token::Comment { .. } => {}
                Token::DtdStart { .. }
                | Token::EmptyDtd { .. }
                | Token::EntityDeclaration { .. }
                | Token::DtdEnd { .. } => {
                    return Err(error(
                        source,
                        at,
                        "DTDs and user-defined entities are unsupported",
                    ));
                }
                Token::ProcessingInstruction { .. } | Token::Cdata { .. } => {
                    return Err(error(
                        source,
                        at,
                        "Processing instructions and CDATA are unsupported",
                    ));
                }
                Token::ElementStart {
                    prefix,
                    local,
                    span,
                } => {
                    unqualified(source, prefix, local)?;
                    if stack.len() >= MAX_DEPTH || elements.len() >= MAX_ELEMENTS {
                        return Err(error(
                            source,
                            at,
                            "XML exceeds its element or nesting budget",
                        ));
                    }
                    if stack.is_empty() && !elements.is_empty() {
                        return Err(error(source, at, "XML requires exactly one root element"));
                    }
                    let index = elements.len();
                    elements.push(Element {
                        name: String::from(local.as_str()),
                        parent: stack.last().copied(),
                        attributes: Vec::new(),
                        span: span.range(),
                        opening_span: span.range(),
                    });
                    pending = Some(index);
                }
                Token::Attribute {
                    prefix,
                    local,
                    value,
                    span,
                } => {
                    unqualified(source, prefix, local)?;
                    if local.as_str() == "xmlns" {
                        return Err(error(source, at, "XML namespaces are unsupported"));
                    }
                    let index = pending
                        .ok_or_else(|| error(source, at, "Attribute outside an opening element"))?;
                    let element = &mut elements[index];
                    if attributes >= MAX_ATTRIBUTES
                        || element.attributes.len() >= MAX_ATTRIBUTES_PER_ELEMENT
                    {
                        return Err(error(source, at, "XML exceeds its attribute budget"));
                    }
                    if element.attribute(local.as_str()).is_some() {
                        return Err(error(source, at, "Duplicate XML attribute"));
                    }
                    element.attributes.push(Attribute {
                        name: String::from(local.as_str()),
                        value: decode(source, value, true)?,
                        span: span.range(),
                        value_span: value.range(),
                    });
                    attributes += 1;
                }
                Token::ElementEnd { end, span } => match end {
                    ElementEnd::Open | ElementEnd::Empty => {
                        let index = pending
                            .take()
                            .ok_or_else(|| error(source, at, "Opening element is unavailable"))?;
                        elements[index].opening_span.end = span.end();
                        elements[index].span.end = span.end();
                        if end == ElementEnd::Open {
                            stack.push(index);
                        }
                    }
                    ElementEnd::Close(prefix, local) => {
                        unqualified(source, prefix, local)?;
                        let index = stack.pop().ok_or_else(|| {
                            error(source, at, "Closing element has no matching opener")
                        })?;
                        if elements[index].name != local.as_str() {
                            return Err(error(
                                source,
                                at,
                                "Closing element does not match its opener",
                            ));
                        }
                        elements[index].span.end = span.end();
                    }
                },
                Token::Text { text } => {
                    let value = decode(source, text, false)?;
                    if let Some(parent) = stack.last().copied() {
                        if texts.len() >= MAX_TEXTS {
                            return Err(error(source, at, "XML exceeds its text-record budget"));
                        }
                        texts.push(Text {
                            parent,
                            value,
                            span: text.range(),
                        });
                    } else if !value.trim_matches([' ', '\t', '\r', '\n']).is_empty() {
                        return Err(error(source, at, "Text must be inside the root element"));
                    }
                }
            }
        }
        if elements.is_empty() || !stack.is_empty() || pending.is_some() {
            return Err(error(
                source,
                source.len(),
                "XML requires one complete root element",
            ));
        }
        Ok(Self {
            source: Arc::from(source),
            elements,
            texts,
        })
    }
    pub fn source(&self) -> &str {
        &self.source
    }
    /// Source order; parent indices address this same slice.
    pub fn elements(&self) -> &[Element] {
        &self.elements
    }
    pub fn root(&self) -> &Element {
        &self.elements[0]
    }
    pub fn texts(&self) -> &[Text] {
        &self.texts
    }
}
pub fn escape(value: &str) -> String {
    let mut result = String::new();
    for c in value.chars() {
        match c {
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            '"' => result.push_str("&quot;"),
            '\'' => result.push_str("&apos;"),
            '\n' => result.push_str("&#10;"),
            '\r' => result.push_str("&#13;"),
            '\t' => result.push_str("&#9;"),
            _ => result.push(c),
        }
    }
    result
}
impl Element {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn parent(&self) -> Option<usize> {
        self.parent
    }
    pub fn attributes(&self) -> &[Attribute] {
        &self.attributes
    }
    pub fn attribute(&self, name: &str) -> Option<&Attribute> {
        self.attributes.iter().find(|a| a.name == name)
    }
    pub fn span(&self) -> Range<usize> {
        self.span.clone()
    }
    pub fn opening_span(&self) -> Range<usize> {
        self.opening_span.clone()
    }
}
impl Attribute {
    pub fn name(&self) -> &str {
        &self.name
    }
    /// XML-normalized value; spans still refer to the original escaped bytes.
    pub fn value(&self) -> &str {
        &self.value
    }
    pub fn span(&self) -> Range<usize> {
        self.span.clone()
    }
    pub fn value_span(&self) -> Range<usize> {
        self.value_span.clone()
    }
}
impl Text {
    pub fn parent(&self) -> usize {
        self.parent
    }
    pub fn value(&self) -> &str {
        &self.value
    }
    pub fn span(&self) -> Range<usize> {
        self.span.clone()
    }
}
fn unqualified(source: &str, prefix: StrSpan<'_>, local: StrSpan<'_>) -> Result<(), Diagnostic> {
    if !prefix.is_empty() || local.as_str().contains(':') || local.as_str() == "xmlns" {
        return Err(error(
            source,
            local.start(),
            "XML namespaces are unsupported",
        ));
    }
    Ok(())
}
pub(crate) fn error(source: &str, offset: usize, message: &str) -> Diagnostic {
    let pos = Stream::from(source).gen_text_pos_from(offset);
    Diagnostic {
        message: String::from(message),
        line: pos.row as usize,
        column: pos.col as usize,
    }
}
fn decode(source: &str, span: StrSpan<'_>, attribute: bool) -> Result<String, Diagnostic> {
    let raw = span.as_str();
    let mut value = String::with_capacity(raw.len());
    let mut position = 0;
    while position < raw.len() {
        let c = raw[position..].chars().next().expect("UTF-8 boundary");
        if c == '&' {
            let mut stream = Stream::from(&raw[position..]);
            let reference = stream.consume_reference().map_err(|_| {
                error(
                    source,
                    span.start() + position,
                    "Invalid XML character reference",
                )
            })?;
            let Reference::Char(c) = reference else {
                return Err(error(
                    source,
                    span.start() + position,
                    "User-defined XML entities are unsupported",
                ));
            };
            if !c.is_xml_char() {
                return Err(error(
                    source,
                    span.start() + position,
                    "Invalid XML character reference",
                ));
            }
            // xmlparser substitutes U+FFFD for numeric surrogates/out-of-range values.
            // Reject those references rather than silently changing authored text.
            let reference = &raw[position..position + stream.pos()];
            if let Some(number) = reference
                .strip_prefix("&#")
                .and_then(|s| s.strip_suffix(';'))
            {
                let (number, radix) = number.strip_prefix('x').map_or((number, 10), |s| (s, 16));
                if u32::from_str_radix(number, radix)
                    .ok()
                    .and_then(char::from_u32)
                    .is_none()
                {
                    return Err(error(
                        source,
                        span.start() + position,
                        "Invalid XML Unicode scalar reference",
                    ));
                }
            }
            value.push(c);
            position += stream.pos();
        } else {
            if !c.is_xml_char() || attribute && c == '<' {
                return Err(error(
                    source,
                    span.start() + position,
                    "Invalid XML character",
                ));
            }
            position += c.len_utf8();
            if c == '\r' {
                if raw.as_bytes().get(position) == Some(&b'\n') {
                    position += 1;
                }
                value.push(if attribute { ' ' } else { '\n' });
            } else if attribute && matches!(c, '\n' | '\t') {
                value.push(' ');
            } else {
                value.push(c);
            }
        }
    }
    Ok(value)
}
