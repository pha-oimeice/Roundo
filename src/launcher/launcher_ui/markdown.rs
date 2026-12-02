use bevy::{
    prelude::*,
    text::{FontStyle, FontWeight, TextBackgroundColor, TextSpan},
};
use roundo_infrastructure::mod_manager::asset_manager::markdown::{
    Event, HeadingLevel, MarkdownDocument, Tag, TagEnd,
};

use super::{DIVIDER, SIDEBAR};

type Events = std::iter::Peekable<std::vec::IntoIter<Event<'static>>>;

pub(super) struct MarkdownArticle(Vec<Block>);

impl MarkdownArticle {
    pub(super) fn from_document(document: MarkdownDocument) -> Result<Self, String> {
        blocks(&mut document.events.into_iter().peekable(), None).map(Self)
    }

    pub(super) fn spawn(&self, commands: &mut Commands, parent: Entity, font: &Handle<Font>) {
        spawn_blocks(&self.0, commands, parent, font);
    }
}

enum Block {
    Text(Vec<Span>),
    Heading(HeadingLevel, Vec<Span>),
    Code(Vec<Span>),
    Quote(Vec<Block>),
    List(Option<u64>, Vec<Vec<Block>>),
    Rule,
}

#[derive(Clone, Copy, Default)]
struct Style {
    strong: bool,
    emphasis: bool,
    code: bool,
}

struct Span(String, Style);

fn blocks(events: &mut Events, end: Option<TagEnd>) -> Result<Vec<Block>, String> {
    let mut result = Vec::new();
    loop {
        let block = match events.peek() {
            None if end.is_none() => return Ok(result),
            Some(Event::End(tag)) if Some(*tag) == end => {
                events.next();
                return Ok(result);
            }
            Some(Event::Start(Tag::Paragraph)) => {
                events.next();
                Block::Text(text(events, Some(TagEnd::Paragraph))?)
            }
            Some(Event::Start(Tag::Heading { level, .. })) => {
                let level = *level;
                events.next();
                Block::Heading(level, text(events, Some(TagEnd::Heading(level)))?)
            }
            Some(Event::Start(Tag::CodeBlock(_))) => {
                events.next();
                Block::Code(text(events, Some(TagEnd::CodeBlock))?)
            }
            Some(Event::Start(Tag::BlockQuote(kind))) => {
                let end = TagEnd::BlockQuote(*kind);
                events.next();
                Block::Quote(blocks(events, Some(end))?)
            }
            Some(Event::Start(Tag::List(start))) => {
                let start = *start;
                events.next();
                let mut items = Vec::new();
                loop {
                    match events.next() {
                        Some(Event::Start(Tag::Item)) => {
                            items.push(blocks(events, Some(TagEnd::Item))?)
                        }
                        Some(Event::End(TagEnd::List(ordered))) if ordered == start.is_some() => {
                            break;
                        }
                        other => {
                            return Err(format!(
                                "expected a Markdown list item or end of list, got {other:?}"
                            ));
                        }
                    }
                }
                Block::List(start, items)
            }
            Some(Event::Rule) => {
                events.next();
                Block::Rule
            }
            Some(Event::End(_)) | None => {
                return Err(format!(
                    "expected Markdown end {end:?}, got {:?}",
                    events.peek()
                ));
            }
            // CommonMark omits paragraph tags for the text in tight list items.
            _ => Block::Text(text(events, None)?),
        };
        result.push(block);
    }
}

fn text(events: &mut Events, end: Option<TagEnd>) -> Result<Vec<Span>, String> {
    let mut text = Vec::new();
    append_text(events, end, Style::default(), &mut text)?;
    Ok(text)
}

fn append_text(
    events: &mut Events,
    end: Option<TagEnd>,
    style: Style,
    out: &mut Vec<Span>,
) -> Result<(), String> {
    loop {
        match events.peek() {
            None if end.is_none() => return Ok(()),
            Some(Event::End(tag)) if Some(*tag) == end => {
                events.next();
                return Ok(());
            }
            Some(
                Event::Start(
                    Tag::BlockQuote(_)
                    | Tag::List(_)
                    | Tag::CodeBlock(_)
                    | Tag::Heading { .. }
                    | Tag::Paragraph,
                )
                | Event::End(_)
                | Event::Rule,
            ) if end.is_none() && !out.is_empty() => return Ok(()),
            _ => {}
        }
        match events.next() {
            Some(Event::Text(value)) => out.push(Span(value.into_string(), style)),
            Some(Event::Code(value)) => out.push(Span(
                value.into_string(),
                Style {
                    code: true,
                    ..style
                },
            )),
            Some(Event::SoftBreak) => out.push(Span(" ".into(), style)),
            Some(Event::HardBreak) => out.push(Span("\n".into(), style)),
            Some(Event::Start(Tag::Strong)) => append_text(
                events,
                Some(TagEnd::Strong),
                Style {
                    strong: true,
                    ..style
                },
                out,
            )?,
            Some(Event::Start(Tag::Emphasis)) => append_text(
                events,
                Some(TagEnd::Emphasis),
                Style {
                    emphasis: true,
                    ..style
                },
                out,
            )?,
            Some(Event::Start(Tag::Link { dest_url, .. })) => {
                append_text(events, Some(TagEnd::Link), style, out)?;
                out.push(Span(format!(" ({dest_url})"), style));
            }
            Some(Event::Start(Tag::Image { .. })) => {
                return Err("Markdown images are not supported in Manual".into());
            }
            Some(Event::Start(Tag::HtmlBlock) | Event::InlineHtml(_)) => {
                return Err("raw HTML is not supported in Manual".into());
            }
            other => return Err(format!("unsupported Markdown event {other:?}")),
        }
    }
}

fn column() -> Node {
    Node {
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.0,
        min_width: px(0),
        row_gap: px(6),
        ..Default::default()
    }
}

fn spawn_blocks(blocks: &[Block], commands: &mut Commands, parent: Entity, font: &Handle<Font>) {
    for block in blocks {
        match block {
            Block::Text(spans) => spawn_text(commands, parent, font, spans, 16.0, false, false),
            Block::Heading(level, spans) => {
                spawn_text(
                    commands,
                    parent,
                    font,
                    spans,
                    30.0 - 2.0 * (*level as u8) as f32,
                    true,
                    false,
                );
            }
            Block::Code(spans) => spawn_text(commands, parent, font, spans, 15.0, false, true),
            Block::Rule => {
                commands.spawn((
                    Node {
                        height: px(1),
                        flex_shrink: 0.0,
                        ..Default::default()
                    },
                    BackgroundColor(DIVIDER),
                    ChildOf(parent),
                ));
            }
            Block::Quote(blocks) => {
                let quote = commands
                    .spawn((
                        Node {
                            border: UiRect::left(px(2)),
                            padding: UiRect::left(px(12)),
                            ..column()
                        },
                        BorderColor::all(DIVIDER),
                        ChildOf(parent),
                    ))
                    .id();
                spawn_blocks(blocks, commands, quote, font);
            }
            Block::List(start, items) => {
                let list = commands.spawn((column(), ChildOf(parent))).id();
                for (offset, blocks) in items.iter().enumerate() {
                    let row = commands
                        .spawn((
                            Node {
                                column_gap: px(8),
                                padding: UiRect::left(px(10)),
                                ..Default::default()
                            },
                            ChildOf(list),
                        ))
                        .id();
                    let marker = start
                        .map_or_else(|| "•".into(), |first| format!("{}.", first + offset as u64));
                    commands.spawn((
                        Text::new(marker),
                        text_font(font, 16.0, false, false),
                        Node {
                            flex_shrink: 0.0,
                            ..Default::default()
                        },
                        ChildOf(row),
                    ));
                    let body = commands
                        .spawn((
                            Node {
                                flex_grow: 1.0,
                                flex_basis: px(0),
                                ..column()
                            },
                            ChildOf(row),
                        ))
                        .id();
                    spawn_blocks(blocks, commands, body, font);
                }
            }
        }
    }
}

fn spawn_text(
    commands: &mut Commands,
    parent: Entity,
    font: &Handle<Font>,
    spans: &[Span],
    size: f32,
    heading: bool,
    code: bool,
) {
    let root = commands
        .spawn((
            Text::default(),
            text_font(font, size, heading, false),
            Node {
                flex_shrink: 0.0,
                min_width: px(0),
                padding: if code {
                    UiRect::all(px(8))
                } else {
                    UiRect::ZERO
                },
                ..Default::default()
            },
            BackgroundColor(if code { SIDEBAR } else { Color::NONE }),
            ChildOf(parent),
        ))
        .id();
    for Span(text, style) in spans {
        let mut span = commands.spawn((
            TextSpan::new(text.clone()),
            text_font(font, size, heading || style.strong, style.emphasis),
            ChildOf(root),
        ));
        if style.code {
            span.insert(TextBackgroundColor(SIDEBAR));
        }
    }
}

fn text_font(font: &Handle<Font>, size: f32, strong: bool, emphasis: bool) -> TextFont {
    TextFont {
        font: font.clone().into(),
        font_size: FontSize::Px(size),
        weight: if strong {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        },
        style: if emphasis {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
        ..Default::default()
    }
}
