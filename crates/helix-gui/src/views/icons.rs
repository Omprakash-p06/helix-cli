use rune::{Color, El, LineCap, Shape, canvas};

/// All toolbar artwork shares a 16-unit grid and a centered 26-unit hit target.
pub(super) fn icon(symbol: &str, color: Color) -> El {
    let path = match symbol {
        "search" => "M11 6.5A4.5 4.5 0 1 1 2 6.5A4.5 4.5 0 1 1 11 6.5M10 10L14 14",
        "+" => "M3 8H13M8 3V13",
        "≡" => "M2 4H14M4 8H12M6 12H10",
        "×" => "M4 4L12 12M12 4L4 12",
        "←" => "M2 8H14M7 3L2 8L7 13",
        "→" => "M2 8H14M9 3L14 8L9 13",
        "↑" => "M8 14V2M3 7L8 2L13 7",
        "↗" => "M3 13L13 3M6 3H13V10",
        "restore" => "M2 8H8V14M14 8H8V2",
        "↵" => "M2 4H14M2 8H11A2.5 2.5 0 0 1 11 13H8M10 11L8 13L10 15M2 13H4",
        "⌃" => "M3.5 10L8 5.5L12.5 10",
        "⌄" => "M3.5 6L8 10.5L12.5 6",
        "›" => "M6 3.5L10.5 8L6 12.5",
        "◫" => "M2 2.5H14V13.5H2ZM6 3V13",
        "◨" => "M2 2.5H14V13.5H2ZM10 3V13",
        "⧉" => "M6 6H14V14H6ZM4 10H2V2H10V4",
        "⚙" => {
            "M2 5H5M9 5H14M2 11H9M13 11H14M9 5A2 2 0 1 1 5 5A2 2 0 1 1 9 5M13 11A2 2 0 1 1 9 11A2 2 0 1 1 13 11"
        }
        "◇" => "M8 1.5L14 5V11L8 14.5L2 11V5ZM2 5L8 8.5L14 5M8 8.5V14",
        "⌁" => "M1 8H4L6 3L9 13L11 8H15",
        "?" => "M14 8A6 6 0 1 1 2 8A6 6 0 1 1 14 8M6.3 6A1.75 1.75 0 1 1 9 7.5L8 8.5V9M8 11V11.2",
        "◎" => "M14 8A6 6 0 1 1 2 8A6 6 0 1 1 14 8M2 8H14M8 2Q3 8 8 14Q13 8 8 2",
        _ => return rune::text(symbol.to_owned()).font(super::BODY).color(color),
    };
    canvas(
        Shape::new()
            .view_box(16., 16.)
            .stroke_svg(path, 1.35, LineCap::Round, color),
    )
    .size(16., 16.)
}
