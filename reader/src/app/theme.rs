use blit_gui::{color::Color, style::Border, text::TextStyle};

pub mod color {
    use blit_gui::color::Color;

    pub const FG: Color = Color::rgb(0, 0, 0);
    pub const MUTED: Color = Color::rgb(72, 72, 72);
    pub const RULE: Color = Color::rgb(176, 176, 176);
    pub const SURFACE: Color = Color::rgb(236, 236, 236);
    pub const BG: Color = Color::rgb(255, 255, 255);
    pub const SCRIM: Color = Color::rgba(0, 0, 0, 84);
}

pub mod sz {
    pub const RULE: f32 = 1.5;
    pub const BORDER: f32 = 2.5;
    pub const RULE_STRONG: f32 = 3.0;

    pub const XS: f32 = 10.0;
    pub const SM: f32 = 14.0;
    pub const MD: f32 = 20.0;
    pub const LG: f32 = 28.0;
    pub const XL: f32 = 36.0;

    pub const HIT: f32 = 16.0;
    pub const HIT_SM: f32 = 12.0;

    pub const TEXT_XS: f32 = 24.0;
    pub const TEXT_SM: f32 = 28.0;
    pub const TEXT_MD: f32 = 32.0;
    pub const TEXT_LG: f32 = 36.0;
    pub const TEXT_XL: f32 = 42.0;

    pub const ICON_SM: f32 = 28.0;
    pub const ICON_MD: f32 = 34.0;
    pub const ICON_LG: f32 = 48.0;

    pub const BTN: f32 = 76.0;
    pub const BTN_LG: f32 = 80.0;
    pub const ROW: f32 = 126.0;
    pub const ROW_LG: f32 = 142.0;
    pub const TILE: f32 = 152.0;
}

pub fn text(size: f32, color: Color) -> TextStyle<'static> {
    TextStyle::new().size(size).color(color)
}

pub fn text_bold(size: f32, color: Color) -> TextStyle<'static> {
    TextStyle::new().size(size).weight(700).color(color)
}

pub fn border(color: Color) -> Border<'static> {
    Border::solid(sz::BORDER, color)
}
