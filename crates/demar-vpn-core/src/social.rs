//! Social profile links — parity C# `SocialLinks`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocialIcon {
    X,
    Bluesky,
    Threads,
    Telegram,
    GitHub,
}

pub struct SocialLink {
    pub icon: SocialIcon,
    pub url: &'static str,
}

pub const ALL: &[SocialLink] = &[
    SocialLink {
        icon: SocialIcon::X,
        url: "https://x.com/DemarLtd",
    },
    SocialLink {
        icon: SocialIcon::Bluesky,
        url: "https://bsky.app/profile/demarltd.bsky.social/",
    },
    SocialLink {
        icon: SocialIcon::Threads,
        url: "https://www.threads.com/@demarltd",
    },
    SocialLink {
        icon: SocialIcon::Telegram,
        url: "https://t.me/demarvpn",
    },
    SocialLink {
        icon: SocialIcon::GitHub,
        url: "https://github.com/demartltd/VpnClientWindowsRust/",
    },
];
