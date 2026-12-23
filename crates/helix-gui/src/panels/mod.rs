macro_rules! panel {
    ($ty:ty,$name:literal,$title:literal) => {
        impl Focusable for $ty {
            fn focus_handle(&self, _: &App) -> FocusHandle {
                self.focus.clone()
            }
        }
        impl EventEmitter<gpui_kit::base::dock::PanelEvent> for $ty {}
        impl gpui_kit::base::dock::Panel for $ty {
            fn panel_name(&self) -> &'static str {
                $name
            }
        }
        impl gpui_kit::component::dock::Panel for $ty {
            fn tab_name(&self, _: &App) -> Option<SharedString> {
                Some($title.into())
            }
            fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().child($title)
            }
            fn inner_padding(&self, _: &App) -> bool {
                false
            }
            fn title_bar(&self, _: &App) -> bool {
                false
            }
        }
    };
}
pub mod chat;
pub mod inspector;
pub mod sidebar;

use crate::state::{telemetry_entity::TelemetryEntity, workspace_store::WorkspaceStore};
use chat::ChatPanel;
use gpui_kit::*;
use inspector::InspectorPanel;
use sidebar::SidebarPanel;
use std::sync::Arc;

macro_rules! cached_panel {
    ($wrapper:ident, $inner:ty, $name:literal, $title:literal) => {
        struct $wrapper {
            inner: Entity<$inner>,
            focus: FocusHandle,
        }
        panel!($wrapper, $name, $title);
        impl Render for $wrapper {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                self.inner
                    .clone()
                    .cached(StyleRefinement::default().size_full())
            }
        }
        impl $wrapper {
            fn mount(inner: Entity<$inner>, cx: &mut App) -> Entity<Self> {
                let focus = inner.focus_handle(cx);
                cx.new(|_| Self { focus, inner })
            }
        }
    };
}
cached_panel!(CachedSidebar, SidebarPanel, "helix-sidebar", "Workspaces");
cached_panel!(
    CachedInspector,
    InspectorPanel,
    "helix-inspector",
    "Inspector"
);

pub(crate) fn create(
    telemetry: &Entity<TelemetryEntity>,
    workspace: &Entity<WorkspaceStore>,
    w: &mut Window,
    cx: &mut App,
) -> (
    Entity<ChatPanel>,
    Entity<SidebarPanel>,
    Entity<InspectorPanel>,
) {
    let inspector = cx.new(|cx| InspectorPanel::new(workspace, w, cx));
    let chat = cx.new(|cx| ChatPanel::new(telemetry, &inspector, workspace, w, cx));
    let sidebar = cx.new(|cx| SidebarPanel::new(&chat, workspace, w, cx));
    (chat, sidebar, inspector)
}

pub(crate) fn handles(
    chat: &Entity<ChatPanel>,
    sidebar: &Entity<SidebarPanel>,
    inspector: &Entity<InspectorPanel>,
    cx: &mut App,
) -> [Arc<dyn gpui_kit::base::dock::PanelView>; 3] {
    use gpui_kit::component::dock::panel_handle;
    [
        panel_handle(CachedSidebar::mount(sidebar.clone(), cx)),
        panel_handle(chat.clone()),
        panel_handle(CachedInspector::mount(inspector.clone(), cx)),
    ]
}
