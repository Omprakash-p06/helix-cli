use gpui_kit::{
    ElementId, SharedString,
    component::{
        IconName, Sizable,
        button::{Button, ButtonVariants},
    },
};

pub(crate) fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    let label = label.into();
    Button::new(id)
        .accessibility_label(label.clone())
        .label(label)
        .small()
        .ghost()
}

pub(crate) fn icon_button(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
) -> Button {
    let label = label.into();
    Button::new(id)
        .icon(icon)
        .accessibility_label(label.clone())
        .tooltip(label)
        .small()
        .ghost()
}

pub mod harness_pill;
pub mod model_tray;
pub mod research_banner;
pub mod skeleton;
pub mod thinking_bar;
pub mod tool_card;
