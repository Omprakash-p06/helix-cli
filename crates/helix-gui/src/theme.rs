use rune::{Color, TextStyle};
pub const BODY: TextStyle = TextStyle::new(14., 400.);
pub const SMALL: TextStyle = TextStyle::new(12., 500.);
pub const BOLD: TextStyle = TextStyle::new(13., 650.);
pub const MONO: TextStyle = TextStyle::new(12., 450.).mono().features("'tnum' 1");
#[derive(Clone, Copy, Debug)]
pub struct Pal {
    pub base: Color,
    pub surface: Color,
    pub card: Color,
    pub hover: Color,
    pub line: Color,
    pub border: Color,
    pub focus: Color,
    pub text: Color,
    pub secondary: Color,
    pub muted: Color,
    pub green: Color,
    pub red: Color,
    pub link: Color,
    pub amber: Color,
}
pub fn palette() -> Pal {
    let c = Color::srgb;
    Pal {
        base: c(0x09090B),
        surface: c(0x111113),
        card: c(0x18181B),
        hover: c(0x1F1F23),
        line: c(0x1C1C20),
        border: c(0x27272A),
        focus: c(0x3F3F46),
        text: c(0xF4F4F5),
        secondary: c(0xA1A1AA),
        muted: c(0x63636B),
        green: c(0x4ADE80),
        red: c(0xF87171),
        link: c(0x60A5FA),
        amber: c(0xFBBF24),
    }
}
