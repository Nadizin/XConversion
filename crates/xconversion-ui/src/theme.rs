use iced::widget::{
    button, checkbox, container, pick_list, progress_bar, scrollable, slider, text_input,
};
use iced::{Border, Color, Element, Length, Theme};

// Pure AMOLED Black & White palette
pub const BG_PURE_BLACK: Color = Color::from_rgb(0.0, 0.0, 0.0);
pub const BG_SURFACE: Color = Color::from_rgb(0.04, 0.04, 0.04); // #0A0A0A
pub const BG_ELEVATED: Color = Color::from_rgb(0.08, 0.08, 0.08); // #141414
pub const BORDER_SUBTLE: Color = Color::from_rgb(0.14, 0.14, 0.14); // #242424
pub const BORDER_STRONG: Color = Color::from_rgb(0.28, 0.28, 0.28); // #474747
pub const TEXT_PRIMARY: Color = Color::from_rgb(1.0, 1.0, 1.0); // #FFFFFF
pub const TEXT_MUTED: Color = Color::from_rgb(0.56, 0.56, 0.56); // #8F8F8F
pub const ACCENT_OK: Color = Color::from_rgb(0.16, 0.80, 0.44); // #29CC70
pub const ACCENT_WARN: Color = Color::from_rgb(0.95, 0.68, 0.18);
pub const ACCENT_ERR: Color = Color::from_rgb(0.94, 0.27, 0.27); // #EF4444

pub fn amoled_theme() -> Theme {
    Theme::custom(
        "XConversion AMOLED".to_string(),
        iced::theme::Palette {
            background: BG_PURE_BLACK,
            text: TEXT_PRIMARY,
            primary: TEXT_PRIMARY,
            success: ACCENT_OK,
            danger: ACCENT_ERR,
        },
    )
}

pub fn root_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(BG_PURE_BLACK.into()),
        text_color: Some(TEXT_PRIMARY),
        ..Default::default()
    }
}

pub fn card_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(BG_SURFACE.into()),
        text_color: Some(TEXT_PRIMARY),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

pub fn pill_style(border_color: Color, text_color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(BG_ELEVATED.into()),
        text_color: Some(text_color),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 999.0.into(),
        },
        ..Default::default()
    }
}

pub fn primary_button(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Color::from_rgb(0.88, 0.88, 0.88),
        button::Status::Pressed => Color::from_rgb(0.76, 0.76, 0.76),
        button::Status::Disabled => Color::from_rgb(0.22, 0.22, 0.22),
        button::Status::Active => TEXT_PRIMARY,
    };
    let txt = match status {
        button::Status::Disabled => TEXT_MUTED,
        _ => BG_PURE_BLACK,
    };
    button::Style {
        background: Some(bg.into()),
        text_color: txt,
        border: Border {
            color: bg,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

pub fn ghost_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (bg, border_c) = match status {
        button::Status::Hovered => (BG_ELEVATED, BORDER_STRONG),
        button::Status::Pressed => (Color::from_rgb(0.12, 0.12, 0.12), TEXT_PRIMARY),
        _ => (BG_SURFACE, BORDER_SUBTLE),
    };
    button::Style {
        background: Some(bg.into()),
        text_color: TEXT_PRIMARY,
        border: Border {
            color: border_c,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

pub fn danger_button(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Color::from_rgb(0.22, 0.05, 0.05),
        _ => Color::from_rgb(0.12, 0.03, 0.03),
    };
    button::Style {
        background: Some(bg.into()),
        text_color: ACCENT_ERR,
        border: Border {
            color: Color::from_rgb(0.45, 0.12, 0.12),
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

pub fn tab_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme: &Theme, status: button::Status| {
        if active {
            button::Style {
                background: Some(TEXT_PRIMARY.into()),
                text_color: BG_PURE_BLACK,
                border: Border {
                    color: TEXT_PRIMARY,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            }
        } else {
            let bg = match status {
                button::Status::Hovered => BG_ELEVATED,
                _ => BG_PURE_BLACK,
            };
            button::Style {
                background: Some(bg.into()),
                text_color: TEXT_MUTED,
                border: Border {
                    color: BORDER_SUBTLE,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            }
        }
    }
}

pub fn sidebar_item_button(
    selected: bool,
    enabled: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme: &Theme, status: button::Status| {
        if selected {
            button::Style {
                background: Some(TEXT_PRIMARY.into()),
                text_color: BG_PURE_BLACK,
                border: Border {
                    color: TEXT_PRIMARY,
                    width: 1.0,
                    radius: 6.0.into(),
                },
                ..Default::default()
            }
        } else {
            let bg = match status {
                button::Status::Hovered => BG_ELEVATED,
                _ => BG_PURE_BLACK,
            };
            let txt = if enabled {
                TEXT_PRIMARY
            } else {
                Color::from_rgb(0.38, 0.38, 0.38)
            };
            button::Style {
                background: Some(bg.into()),
                text_color: txt,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 6.0.into(),
                },
                ..Default::default()
            }
        }
    }
}

pub fn segment_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme: &Theme, status: button::Status| {
        if active {
            button::Style {
                background: Some(TEXT_PRIMARY.into()),
                text_color: BG_PURE_BLACK,
                border: Border {
                    color: TEXT_PRIMARY,
                    width: 1.0,
                    radius: 6.0.into(),
                },
                ..Default::default()
            }
        } else {
            let bg = match status {
                button::Status::Hovered => BG_ELEVATED,
                _ => BG_SURFACE,
            };
            button::Style {
                background: Some(bg.into()),
                text_color: TEXT_MUTED,
                border: Border {
                    color: BORDER_SUBTLE,
                    width: 1.0,
                    radius: 6.0.into(),
                },
                ..Default::default()
            }
        }
    }
}

pub fn amoled_slider(_theme: &Theme, status: slider::Status) -> slider::Style {
    let handle_bg = match status {
        slider::Status::Hovered | slider::Status::Dragged => TEXT_PRIMARY,
        slider::Status::Active => Color::from_rgb(0.92, 0.92, 0.92),
    };
    slider::Style {
        rail: slider::Rail {
            backgrounds: (TEXT_PRIMARY.into(), BORDER_SUBTLE.into()),
            width: 4.0,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 2.0.into(),
            },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 7.0 },
            background: handle_bg.into(),
            border_width: 1.0,
            border_color: BG_PURE_BLACK,
        },
    }
}

pub fn amoled_text_input(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let border_c = match status {
        text_input::Status::Focused => TEXT_PRIMARY,
        text_input::Status::Hovered => BORDER_STRONG,
        _ => BORDER_SUBTLE,
    };
    text_input::Style {
        background: BG_SURFACE.into(),
        border: Border {
            color: border_c,
            width: 1.0,
            radius: 6.0.into(),
        },
        icon: TEXT_MUTED,
        placeholder: TEXT_MUTED,
        value: TEXT_PRIMARY,
        selection: Color::from_rgb(0.25, 0.25, 0.25),
    }
}

pub fn amoled_checkbox(_theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let (bg, icon_c, border_c) = match status {
        checkbox::Status::Active { is_checked: true }
        | checkbox::Status::Hovered { is_checked: true } => {
            (TEXT_PRIMARY, BG_PURE_BLACK, TEXT_PRIMARY)
        }
        checkbox::Status::Hovered { is_checked: false } => {
            (BG_ELEVATED, TEXT_PRIMARY, BORDER_STRONG)
        }
        _ => (BG_SURFACE, TEXT_PRIMARY, BORDER_SUBTLE),
    };
    checkbox::Style {
        background: bg.into(),
        icon_color: icon_c,
        border: Border {
            color: border_c,
            width: 1.0,
            radius: 4.0.into(),
        },
        text_color: Some(TEXT_PRIMARY),
    }
}

pub fn amoled_pick_list(_theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let border_c = match status {
        pick_list::Status::Hovered | pick_list::Status::Opened => BORDER_STRONG,
        pick_list::Status::Active => BORDER_SUBTLE,
    };
    pick_list::Style {
        text_color: TEXT_PRIMARY,
        placeholder_color: TEXT_MUTED,
        handle_color: TEXT_PRIMARY,
        background: BG_SURFACE.into(),
        border: Border {
            color: border_c,
            width: 1.0,
            radius: 6.0.into(),
        },
    }
}

pub fn white_progress(_theme: &Theme) -> progress_bar::Style {
    progress_bar::Style {
        background: Color::from_rgb(0.13, 0.13, 0.13).into(),
        bar: TEXT_PRIMARY.into(),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
    }
}

pub fn ok_progress(_theme: &Theme) -> progress_bar::Style {
    progress_bar::Style {
        background: Color::from_rgb(0.13, 0.13, 0.13).into(),
        bar: ACCENT_OK.into(),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
    }
}

pub fn subcard_style(active: bool) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(
            if active {
                BG_ELEVATED
            } else {
                Color::from_rgb(0.06, 0.06, 0.06)
            }
            .into(),
        ),
        text_color: Some(TEXT_PRIMARY),
        border: Border {
            color: if active { TEXT_PRIMARY } else { BORDER_SUBTLE },
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

pub fn mode_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme: &Theme, status: button::Status| {
        if active {
            button::Style {
                background: Some(TEXT_PRIMARY.into()),
                text_color: BG_PURE_BLACK,
                border: Border {
                    color: TEXT_PRIMARY,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            }
        } else {
            let (bg, border_c) = match status {
                button::Status::Hovered => (BG_ELEVATED, BORDER_STRONG),
                button::Status::Pressed => (Color::from_rgb(0.12, 0.12, 0.12), BORDER_STRONG),
                _ => (BG_SURFACE, BORDER_SUBTLE),
            };
            button::Style {
                background: Some(bg.into()),
                text_color: TEXT_PRIMARY,
                border: Border {
                    color: border_c,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            }
        }
    }
}

pub fn accordion_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (bg, border_c) = match status {
        button::Status::Hovered => (BG_ELEVATED, BORDER_STRONG),
        _ => (Color::from_rgb(0.06, 0.06, 0.06), BORDER_SUBTLE),
    };
    button::Style {
        background: Some(bg.into()),
        text_color: TEXT_PRIMARY,
        border: Border {
            color: border_c,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

pub fn amoled_scrollable(_theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let scroller_color = match status {
        scrollable::Status::Dragged {
            is_vertical_scrollbar_dragged: true,
            ..
        }
        | scrollable::Status::Dragged {
            is_horizontal_scrollbar_dragged: true,
            ..
        } => TEXT_PRIMARY,
        scrollable::Status::Hovered {
            is_vertical_scrollbar_hovered: true,
            ..
        }
        | scrollable::Status::Hovered {
            is_horizontal_scrollbar_hovered: true,
            ..
        } => TEXT_MUTED,
        _ => BORDER_STRONG,
    };
    let rail = scrollable::Rail {
        background: Some(Color::from_rgb(0.03, 0.03, 0.03).into()),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        scroller: scrollable::Scroller {
            color: scroller_color,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 999.0.into(),
            },
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
    }
}

pub fn vscroll<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> scrollable::Scrollable<'a, M> {
    scrollable(content)
        .height(Length::Fill)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new()
                .width(6)
                .scroller_width(6)
                .spacing(8),
        ))
        .style(amoled_scrollable)
}
