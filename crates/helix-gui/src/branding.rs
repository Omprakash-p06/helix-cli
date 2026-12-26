use rune::{El, Image, ImageCache, Waker, el};

const HEADER: &[u8] = include_bytes!("../../../assets/media/brand/app/helix-40.png");
const APP: &[u8] = include_bytes!("../../../assets/media/brand/app/helix-256.png");

pub(crate) struct Branding {
    _cache: ImageCache,
    header: Image,
    welcome: Image,
}

impl Branding {
    pub(crate) fn load(waker: Waker) -> Self {
        let cache = ImageCache::new(waker);
        Self {
            header: cache.load(HEADER),
            welcome: cache.load(APP),
            _cache: cache,
        }
    }

    pub(crate) fn header(&self) -> El {
        el().key("header-logo")
            .size(20., 20.)
            .pixels(self.header.pixels())
    }

    pub(crate) fn welcome(&self) -> El {
        el().key("welcome-logo")
            .size(48., 48.)
            .pixels(self.welcome.pixels())
    }
}

pub(crate) fn install_app_icon() -> Result<(), String> {
    rune::set_app_icon(APP)
}
