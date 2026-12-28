use gpui_kit::{component::skeleton::Skeleton, *};
pub const COLUMNS: [f32; 5] = [180., 64., 58., 84., 68.];
#[derive(Debug)]
pub struct FileTreeSkeleton;
#[derive(Debug)]
pub struct ModelTraySkeleton;
#[derive(Debug)]
pub struct DiffSkeleton;
impl FileTreeSkeleton {
    pub fn rows() -> Div {
        div().flex().flex_col().gap_1().children(
            [0.55, 0.72, 0.44, 0.68, 0.5, 0.8, 0.38, 0.62].map(|w| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(24.))
                    .child(Skeleton::new().size(px(14.)))
                    .child(Skeleton::new().w(relative(w)).h_3())
            }),
        )
    }
}
impl ModelTraySkeleton {
    pub fn rows() -> Div {
        div().children((0..4).map(|_| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .h(px(36.))
                .children(COLUMNS.map(|w| Skeleton::new().w(px(w)).h_3()))
        }))
    }
}
impl DiffSkeleton {
    pub fn rows() -> Div {
        div().flex().flex_col().gap_1p5().children((0..12).map(|_| {
            div()
                .flex()
                .gap_2()
                .items_center()
                .h(px(20.))
                .child(Skeleton::new().w(px(36.)).h_3())
                .child(Skeleton::new().flex_1().h_3())
        }))
    }
}
