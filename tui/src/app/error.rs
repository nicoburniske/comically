use super::utils::panel;
use blit_tui::{
    color::Color,
    layout::{flex, Align, Justify},
    text::{HorizontalAlign, TextOptions, TextWrap},
    widget::Text,
    Ui,
};
use std::borrow::Cow;

#[derive(Debug, Clone)]
pub struct ErrorInfo {
    pub title: Cow<'static, str>,
    pub message: Vec<Cow<'static, str>>,
    pub hint: Option<Cow<'static, str>>,
}

impl ErrorInfo {
    pub fn error(
        title: impl Into<Cow<'static, str>>,
        message: impl Into<Cow<'static, str>>,
        hint: Option<Cow<'static, str>>,
    ) -> Self {
        Self {
            title: title.into(),
            message: vec![message.into()],
            hint,
        }
    }

    pub fn unknown_error(error: impl std::fmt::Display) -> Self {
        Self::error("error", error.to_string(), None)
    }

    pub fn show(&self, ui: Ui<'_>) {
        let mut center = ui.layout(
            flex::column()
                .pad(1)
                .align(Align::Stretch)
                .justify(Justify::Center),
        );
        let mut message = center
            .child()
            .layout(flex::column().pad(1).align(Align::Stretch));
        message.insert(panel(&self.title));
        for line in &self.message {
            message.child().insert(
                Text::new(line.as_ref()).color(Color::RED).options(
                    TextOptions::new()
                        .wrap(TextWrap::Word)
                        .horizontal_align(HorizontalAlign::Center),
                ),
            );
        }
        if let Some(hint) = &self.hint {
            message.child().insert(
                Text::new(hint.as_ref()).color(Color::YELLOW).options(
                    TextOptions::new()
                        .wrap(TextWrap::Word)
                        .horizontal_align(HorizontalAlign::Center),
                ),
            );
        }
    }
}
