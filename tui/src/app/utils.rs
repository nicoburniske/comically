use blit::{Atom, AtomCx, Constraints, PhysicalRect, Sides, Size};
use blit_tui::{
    cell::{Cell, CellStyle},
    color::Color,
    interact,
    layout::{flex, Align, Pad, Sizing},
    text::{HorizontalAlign, Text, TextAttributes, TextOptions, TextSource, VerticalAlign},
    widgets::{
        block::{Block, Border, BorderStyle, Title, TitlePosition},
        tint::Tint,
    },
    TuiContext, Ui,
};

pub fn panel(title: &str) -> Block<'_> {
    Block::new()
        .background(Color::Reset)
        .border(Border::new(Color::Reset).style(BorderStyle::Rounded))
        .title(Title::new(title).position(TitlePosition::TopCenter))
}

pub fn button<'a>(
    mut ui: Ui<'_>,
    text: impl Into<TextSource<'a>>,
    enabled: bool,
    color: Color,
) -> bool {
    let press = ui.interact(interact::press());
    let background = if enabled { color } else { Color::DARK_GRAY };
    ui.insert(Block::new().background(background));
    if enabled {
        if press.active {
            ui.insert(Tint::new([0; 3], 32));
        } else if press.hovered {
            ui.insert(Tint::new([255; 3], 24));
        }
    }
    ui.insert(
        Text::new(text)
            .color(if enabled { Color::BLACK } else { Color::GRAY })
            .attributes(if !enabled {
                TextAttributes::DIM
            } else {
                TextAttributes::BOLD
            })
            .options(
                TextOptions::new()
                    .max_lines(1)
                    .horizontal_align(HorizontalAlign::Center)
                    .vertical_align(VerticalAlign::Center),
            ),
    );
    enabled && press.clicked
}

pub fn control<'a>(
    ui: Ui<'_>,
    label: &str,
    key: char,
    value: impl Into<TextSource<'a>>,
    open: bool,
) -> bool {
    let mut column = ui.layout(flex::column().align(Align::Stretch));
    column
        .child()
        .insert(Text::new(format_args!("{label} [{key}]")));
    column
        .child()
        .item(flex::item().height(Sizing::fixed(3)))
        .build(|mut ui: Ui<'_>| {
            let press = ui.interact(interact::press());
            ui.insert(Block::new().background(Color::Reset));
            ui.insert(Tint::new(
                [128; 3],
                if open || press.hovered { 160 } else { 128 },
            ));
            ui.insert(Pad::new(Sides::xy(2, 1)));
            let mut row = ui.layout(flex::row().gap(1).align(Align::Stretch));
            row.child()
                .item(flex::item().width(Sizing::grow()))
                .insert(Text::new(value).options(TextOptions::new().max_lines(1)));
            row.child()
                .item(flex::item().width(Sizing::fixed(1)))
                .insert(Text::new(if open { "▴" } else { "▾" }).color(if open {
                    Color::CYAN
                } else {
                    Color::Reset
                }));
            press.clicked
        })
}

pub fn adjuster(
    ui: Ui<'_>,
    label: &str,
    key: char,
    value: std::fmt::Arguments<'_>,
    selected: bool,
) -> i8 {
    let mut column = ui.layout(flex::column().align(Align::Stretch));
    column.child().insert(
        Text::new(format_args!("{label} [{key}]")).color(if selected {
            Color::YELLOW
        } else {
            Color::Reset
        }),
    );
    let mut row = column
        .child()
        .item(flex::item().height(Sizing::fixed(3)))
        .layout(flex::row().align(Align::Stretch));
    let minus = row
        .child()
        .item(flex::item().width(Sizing::fixed(5)))
        .build(|ui: Ui<'_>| button(ui, "−", true, Color::CYAN));
    row.child().item(flex::item().width(Sizing::grow())).insert(
        Text::new(value).color(Color::CYAN).options(
            TextOptions::new()
                .horizontal_align(HorizontalAlign::Center)
                .vertical_align(VerticalAlign::Center),
        ),
    );
    let plus = row
        .child()
        .item(flex::item().width(Sizing::fixed(5)))
        .build(|ui: Ui<'_>| button(ui, "+", true, Color::CYAN));
    i8::from(plus) - i8::from(minus)
}

pub struct SelectedRow;

impl Atom<TuiContext> for SelectedRow {
    fn measure(&self, _: &mut AtomCx<'_, TuiContext>, constraints: Constraints<i32>) -> Size<i32> {
        constraints.min
    }

    fn paint(&self, cx: &mut AtomCx<'_, TuiContext>, area: PhysicalRect) {
        cx.context_mut()
            .renderer
            .cells(area)
            .clear(Cell::new(' ').style(CellStyle::new().attributes(TextAttributes::INVERSE)));
    }
}
