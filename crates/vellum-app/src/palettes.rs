//! The colors of each theme. All but Vellum's own two are after those of MarkText, see
//! `fonts/LICENSE-MarkText.txt`, with some made lighter or darker so that they can be read.

use crate::theme::{Colors, Palette, rgb};

#[rustfmt::skip]
pub const ALL: &[Palette] = &[
    Palette { id: "cadmium", name: "Cadmium", dark: false, colors: Colors {
        panel: rgb(0xffffff), side: rgb(0xf3f3f3), text: rgb(0x4d4d4d), bright: rgb(0x333333), muted: rgb(0x6f6f6f), dim: rgb(0x8b8b8b), line: rgb(0xe4e4e4), accent: rgb(0x1b945b),
        code: rgb(0xf7f7f7), highlight: rgb(0xffec9c), window: rgb(0xffffff), hover: rgb(0xe8e8e8), active: rgb(0xdcdcdc), selection: rgb(0xc4e3d4), grid: rgb(0xd1d1d1),
        heads: [rgb(0x333333), rgb(0x333333), rgb(0x333333), rgb(0x333333), rgb(0x333333), rgb(0x333333)],
        written: rgb(0x4d4d4d), comment: rgb(0x708090), word: rgb(0x0077aa), string: rgb(0x568100), number: rgb(0x990055), call: rgb(0xcb4460),
    } },
    Palette { id: "vellum-light", name: "Vellum Light", dark: false, colors: Colors {
        panel: rgb(0xffffff), side: rgb(0xf5f6f7), text: rgb(0x26292c), bright: rgb(0x0f1113), muted: rgb(0x5e6163), dim: rgb(0x8d8e90), line: rgb(0xdedfdf), accent: rgb(0x1b7d66),
        code: rgb(0xf3f4f5), highlight: rgb(0xffec9c), window: rgb(0xffffff), hover: rgb(0xe7e8e9), active: rgb(0xd8d9db), selection: rgb(0xc4ddd7), grid: rgb(0xc7c7c8),
        heads: [rgb(0x1b7d66), rgb(0x1b7d66), rgb(0x1b7d66), rgb(0x1b7d66), rgb(0x1b7d66), rgb(0x1b7d66)],
        written: rgb(0x26292c), comment: rgb(0x7c8186), word: rgb(0x7b3fb0), string: rgb(0x3d7a1f), number: rgb(0xb35310), call: rgb(0x2a66b8),
    } },
    Palette { id: "graphite", name: "Graphite", dark: false, colors: Colors {
        panel: rgb(0xf7f7f7), side: rgb(0xececec), text: rgb(0x5a5d5e), bright: rgb(0x4f5354), muted: rgb(0x686a6b), dim: rgb(0x878888), line: rgb(0xdfe0e0), accent: rgb(0x627ea0),
        code: rgb(0xf0f1f3), highlight: rgb(0xfce999), window: rgb(0xf7f7f7), hover: rgb(0xe2e2e2), active: rgb(0xd8d8d8), selection: rgb(0xd0d8e0), grid: rgb(0xcecfcf),
        heads: [rgb(0x607b9c), rgb(0x4e8283), rgb(0x9b7109), rgb(0x7966e9), rgb(0xc15656), rgb(0x6c7b8a)],
        written: rgb(0x505558), comment: rgb(0x848484), word: rgb(0x597392), string: rgb(0x4a7b7d), number: rgb(0x7160db), call: rgb(0x936b09),
    } },
    Palette { id: "ulysses", name: "Ulysses", dark: false, colors: Colors {
        panel: rgb(0xf3f3f3), side: rgb(0xf5f5f5), text: rgb(0x5f5f5f), bright: rgb(0x555555), muted: rgb(0x6d6d6d), dim: rgb(0x8a8a8a), line: rgb(0xdddddd), accent: rgb(0x0b83af),
        code: rgb(0xe7eef0), highlight: rgb(0xfae897), window: rgb(0xf3f3f3), hover: rgb(0xeaeaea), active: rgb(0xe0e0e0), selection: rgb(0xb7d6e1), grid: rgb(0xcccccc),
        heads: [rgb(0x0b80ab), rgb(0x16866b), rgb(0xb85d36), rgb(0x786eb6), rgb(0xbb5488), rgb(0x697887)],
        written: rgb(0x5d5d5d), comment: rgb(0x848484), word: rgb(0x0a78a0), string: rgb(0x147c63), number: rgb(0x7067ab), call: rgb(0xab5732),
    } },
    Palette { id: "ayu-light", name: "Ayu Light", dark: false, colors: Colors {
        panel: rgb(0xfafafa), side: rgb(0xf5f5f5), text: rgb(0x575f66), bright: rgb(0x50575e), muted: rgb(0x6a6f73), dim: rgb(0x8a8d90), line: rgb(0xe2e3e4), accent: rgb(0x3085c1),
        code: rgb(0xf0f0f0), highlight: rgb(0xfdea9a), window: rgb(0xfafafa), hover: rgb(0xeaeaeb), active: rgb(0xdfe0e1), selection: rgb(0xc5dceb), grid: rgb(0xd0d2d4),
        heads: [rgb(0xb4662d), rgb(0x2f82bd), rgb(0x638400), rgb(0x3d8299), rgb(0x8f6bb4), rgb(0xc05a5a)],
        written: rgb(0x575f66), comment: rgb(0x82868a), word: rgb(0xa55d29), string: rgb(0x5b7a00), number: rgb(0x8262a3), call: rgb(0x91682c),
    } },
    Palette { id: "catppuccin-latte", name: "Catppuccin Latte", dark: false, colors: Colors {
        panel: rgb(0xeff1f5), side: rgb(0xeaedf2), text: rgb(0x4c4f69), bright: rgb(0x494c65), muted: rgb(0x686b7c), dim: rgb(0x848693), line: rgb(0xd7d9e0), accent: rgb(0x1e66f5),
        code: rgb(0xe6e9ef), highlight: rgb(0xf9e798), window: rgb(0xeff1f5), hover: rgb(0xdfe2e8), active: rgb(0xd4d7df), selection: rgb(0xb9cdf5), grid: rgb(0xc5c7d1),
        heads: [rgb(0xd20f39), rgb(0xc64e09), rgb(0xa56915), rgb(0x368624), rgb(0x1e66f5), rgb(0x8839ef)],
        written: rgb(0x4c4f69), comment: rgb(0x7d808d), word: rgb(0x8839ef), string: rgb(0x327d22), number: rgb(0xb74808), call: rgb(0x1d62eb),
    } },
    Palette { id: "everforest-light", name: "Everforest Light", dark: false, colors: Colors {
        panel: rgb(0xfdf6e3), side: rgb(0xf8f3de), text: rgb(0x556269), bright: rgb(0x4b575d), muted: rgb(0x697070), dim: rgb(0x8a8d88), line: rgb(0xe4e0d1), accent: rgb(0x748401),
        code: rgb(0xf4f0d9), highlight: rgb(0xfee991), window: rgb(0xfdf6e3), hover: rgb(0xede9d6), active: rgb(0xe1dfce), selection: rgb(0xd9d8a8), grid: rgb(0xd1cfc3),
        heads: [rgb(0xd04745), rgb(0x9c7000), rgb(0x718101), rgb(0x2a8663), rgb(0xb75699), rgb(0x327fa9)],
        written: rgb(0x556269), comment: rgb(0x7b867a), word: rgb(0xb05a1b), string: rgb(0x687701), number: rgb(0xa9508d), call: rgb(0x936a00),
    } },
    Palette { id: "gruvbox-light", name: "Gruvbox Light", dark: false, colors: Colors {
        panel: rgb(0xfbf1c7), side: rgb(0xf3e6bc), text: rgb(0x3c3836), bright: rgb(0x353130), muted: rgb(0x6b665a), dim: rgb(0x89836f), line: rgb(0xded5b1), accent: rgb(0x448285),
        code: rgb(0xebdbb2), highlight: rgb(0xfde786), window: rgb(0xfbf1c7), hover: rgb(0xe6dab3), active: rgb(0xd9cea9), selection: rgb(0xcbd4b6), grid: rgb(0xc9c1a1),
        heads: [rgb(0xcc241d), rgb(0x966b17), rgb(0x7a7915), rgb(0x417d80), rgb(0xaa5e81), rgb(0x537e55)],
        written: rgb(0x3c3836), comment: rgb(0x837668), word: rgb(0x9d0006), string: rgb(0x6a660c), number: rgb(0x8f3f71), call: rgb(0x8a5a0f),
    } },
    Palette { id: "rose-pine-dawn", name: "Rosé Pine Dawn", dark: false, colors: Colors {
        panel: rgb(0xfaf4ed), side: rgb(0xf6eee7), text: rgb(0x575279), bright: rgb(0x544f74), muted: rgb(0x6d687f), dim: rgb(0x8a8693), line: rgb(0xe2dcdc), accent: rgb(0x87739f),
        code: rgb(0xf2e9e1), highlight: rgb(0xfde895), window: rgb(0xfaf4ed), hover: rgb(0xebe3df), active: rgb(0xe0d8d8), selection: rgb(0xdcd2d9), grid: rgb(0xd0cacf),
        heads: [rgb(0x84709b), rgb(0xa86562), rgb(0x9f6b23), rgb(0x286983), rgb(0x4a7f89), rgb(0xad5f75)],
        written: rgb(0x575279), comment: rgb(0x837e8e), word: rgb(0x79668e), string: rgb(0x966421), number: rgb(0x9b5e5b), call: rgb(0x286983),
    } },
    Palette { id: "solarized-light", name: "Solarized Light", dark: false, colors: Colors {
        panel: rgb(0xfdf6e3), side: rgb(0xf5efdc), text: rgb(0x4f6066), bright: rgb(0x45565b), muted: rgb(0x666f6e), dim: rgb(0x858984), line: rgb(0xe3dfd0), accent: rgb(0x2483c5),
        code: rgb(0xeee8d5), highlight: rgb(0xfee991), window: rgb(0xfdf6e3), hover: rgb(0xe9e5d4), active: rgb(0xdedbcc), selection: rgb(0xc5d8db), grid: rgb(0xd0cfc3),
        heads: [rgb(0xdc322f), rgb(0xcb4b16), rgb(0x987300), rgb(0x708100), rgb(0x238780), rgb(0x227dbd)],
        written: rgb(0x4d5d64), comment: rgb(0x768181), word: rgb(0x657400), string: rgb(0x1f7770), number: rgb(0xc23278), call: rgb(0x8a6800),
    } },
    Palette { id: "tokyo-night-light", name: "Tokyo Night Light", dark: false, colors: Colors {
        panel: rgb(0xd5d6db), side: rgb(0xd0d1d6), text: rgb(0x343b58), bright: rgb(0x313753), muted: rgb(0x54596e), dim: rgb(0x6f7381), line: rgb(0xbdbfc7), accent: rgb(0x34548a),
        code: rgb(0xc8c9ce), highlight: rgb(0xeedc8e), window: rgb(0xd5d6db), hover: rgb(0xc5c6cd), active: rgb(0xbabcc4), selection: rgb(0xabb4c6), grid: rgb(0xabaeb9),
        heads: [rgb(0x965027), rgb(0x34548a), rgb(0x33635c), rgb(0x166775), rgb(0x5a4a78), rgb(0x8c4351)],
        written: rgb(0x343b58), comment: rgb(0x696b72), word: rgb(0x5a4a78), string: rgb(0x485e30), number: rgb(0x874823), call: rgb(0x34548a),
    } },
    Palette { id: "material-dark", name: "Material Dark", dark: true, colors: Colors {
        panel: rgb(0x34393f), side: rgb(0x282e35), text: rgb(0xafb4bd), bright: rgb(0xbdc3cd), muted: rgb(0x9fa3aa), dim: rgb(0x80848b), line: rgb(0x44494f), accent: rgb(0xf48237),
        code: rgb(0x3f454c), highlight: rgb(0x575440), window: rgb(0x3b4046), hover: rgb(0x31373e), active: rgb(0x3b4048), selection: rgb(0x79533c), grid: rgb(0x595e65),
        heads: [rgb(0xf48237), rgb(0x56b6c2), rgb(0xc77bde), rgb(0x98c379), rgb(0xe5c07b), rgb(0x61afef)],
        written: rgb(0xf8f8f2), comment: rgb(0x8a97a4), word: rgb(0x66d9ef), string: rgb(0xa6e22e), number: rgb(0xbe9aff), call: rgb(0xe6db74),
    } },
    Palette { id: "vellum-dark", name: "Vellum Dark", dark: true, colors: Colors {
        panel: rgb(0x1c1d1f), side: rgb(0x242628), text: rgb(0xd9dbdd), bright: rgb(0xf3f4f5), muted: rgb(0xa8aaac), dim: rgb(0x7a7c7e), line: rgb(0x353638), accent: rgb(0x6fc7ae),
        code: rgb(0x292b2e), highlight: rgb(0x60542c), window: rgb(0x242527), hover: rgb(0x313335), active: rgb(0x3d3f41), selection: rgb(0x3a5a52), grid: rgb(0x555658),
        heads: [rgb(0x6fc7ae), rgb(0x6fc7ae), rgb(0x6fc7ae), rgb(0x6fc7ae), rgb(0x6fc7ae), rgb(0x6fc7ae)],
        written: rgb(0xd9dbdd), comment: rgb(0x7f858a), word: rgb(0xc792ea), string: rgb(0xa5cf8b), number: rgb(0xf0a070), call: rgb(0x82b4f5),
    } },
    Palette { id: "dark", name: "Dark", dark: true, colors: Colors {
        panel: rgb(0x282828), side: rgb(0x232323), text: rgb(0xbebebe), bright: rgb(0xd4d4d4), muted: rgb(0x979797), dim: rgb(0x737373), line: rgb(0x3c3c3c), accent: rgb(0x409eff),
        code: rgb(0x424344), highlight: rgb(0x685b32), window: rgb(0x303030), hover: rgb(0x2e2e2e), active: rgb(0x393939), selection: rgb(0x315275), grid: rgb(0x555555),
        heads: [rgb(0xd4d4d4), rgb(0xd4d4d4), rgb(0xd4d4d4), rgb(0xd4d4d4), rgb(0xd4d4d4), rgb(0xd4d4d4)],
        written: rgb(0xf8f8f2), comment: rgb(0x8794a2), word: rgb(0x66d9ef), string: rgb(0xa6e22e), number: rgb(0xbd98ff), call: rgb(0xe6db74),
    } },
    Palette { id: "one-dark", name: "One Dark", dark: true, colors: Colors {
        panel: rgb(0x282c34), side: rgb(0x24282f), text: rgb(0x9da5b4), bright: rgb(0xd7dae0), muted: rgb(0x8e94a0), dim: rgb(0x6f757f), line: rgb(0x373c45), accent: rgb(0x5f86d1),
        code: rgb(0x3a3f4b), highlight: rgb(0x685e3a), window: rgb(0x30333b), hover: rgb(0x2c3138), active: rgb(0x353a42), selection: rgb(0x3c4c6d), grid: rgb(0x4b505a),
        heads: [rgb(0xe06c75), rgb(0x61afef), rgb(0x98c379), rgb(0x56b6c2), rgb(0xc678dd), rgb(0xe5c07b)],
        written: rgb(0xb7bdc8), comment: rgb(0x8a8f98), word: rgb(0xce8be2), string: rgb(0x98c379), number: rgb(0xd19a66), call: rgb(0x61afef),
    } },
    Palette { id: "dracula", name: "Dracula", dark: true, colors: Colors {
        panel: rgb(0x282a36), side: rgb(0x242631), text: rgb(0xf8f8f2), bright: rgb(0xf8f8f2), muted: rgb(0xc2c2c1), dim: rgb(0x909194), line: rgb(0x43454e), accent: rgb(0xbd93f9),
        code: rgb(0x44475a), highlight: rgb(0x685c3b), window: rgb(0x30313d), hover: rgb(0x33353f), active: rgb(0x42434c), selection: rgb(0x5e507c), grid: rgb(0x66686e),
        heads: [rgb(0xff79c6), rgb(0xbd93f9), rgb(0x8be9fd), rgb(0x50fa7b), rgb(0xffb86c), rgb(0xf1fa8c)],
        written: rgb(0xf8f8f2), comment: rgb(0x8e99bd), word: rgb(0xff89cd), string: rgb(0x50fa7b), number: rgb(0xc5a0fa), call: rgb(0xf1fa8c),
    } },
    Palette { id: "nord", name: "Nord", dark: true, colors: Colors {
        panel: rgb(0x2e3440), side: rgb(0x2b313c), text: rgb(0xd8dee9), bright: rgb(0xeceff4), muted: rgb(0xacb2bd), dim: rgb(0x838994), line: rgb(0x444a56), accent: rgb(0x81a1c1),
        code: rgb(0x3b4252), highlight: rgb(0x6c6342), window: rgb(0x353b47), hover: rgb(0x373d48), active: rgb(0x434954), selection: rgb(0x4c5b6e), grid: rgb(0x616773),
        heads: [rgb(0x88c0d0), rgb(0x81a1c1), rgb(0x7895b9), rgb(0xb48ead), rgb(0xa3be8c), rgb(0xebcb8b)],
        written: rgb(0xd8dee9), comment: rgb(0x8a94a7), word: rgb(0x90acc8), string: rgb(0xa3be8c), number: rgb(0xbe9eb8), call: rgb(0x88c0d0),
    } },
    Palette { id: "catppuccin-mocha", name: "Catppuccin Mocha", dark: true, colors: Colors {
        panel: rgb(0x1e1e2e), side: rgb(0x1b1b29), text: rgb(0xcdd6f4), bright: rgb(0xcdd6f4), muted: rgb(0xa0a6c1), dim: rgb(0x767a91), line: rgb(0x353648), accent: rgb(0x89b4fa),
        code: rgb(0x313244), highlight: rgb(0x625436), window: rgb(0x262635), hover: rgb(0x272837), active: rgb(0x343545), selection: rgb(0x455477), grid: rgb(0x525569),
        heads: [rgb(0xcba6f7), rgb(0x89b4fa), rgb(0x94e2d5), rgb(0xa6e3a1), rgb(0xf9e2af), rgb(0xfab387)],
        written: rgb(0xcdd6f4), comment: rgb(0x7e8195), word: rgb(0xcba6f7), string: rgb(0xa6e3a1), number: rgb(0xfab387), call: rgb(0x89b4fa),
    } },
    Palette { id: "gruvbox-dark", name: "Gruvbox Dark", dark: true, colors: Colors {
        panel: rgb(0x282828), side: rgb(0x222424), text: rgb(0xebdbb2), bright: rgb(0xebdbb2), muted: rgb(0xb8ac8e), dim: rgb(0x8a826d), line: rgb(0x413f3a), accent: rgb(0x83a598),
        code: rgb(0x3c3836), highlight: rgb(0x685b32), window: rgb(0x303030), hover: rgb(0x30312e), active: rgb(0x3e3e38), selection: rgb(0x495550), grid: rgb(0x625e51),
        heads: [rgb(0xfb4934), rgb(0xfabd2f), rgb(0xb8bb26), rgb(0x83a598), rgb(0xd3869b), rgb(0x8ec07c)],
        written: rgb(0xebdbb2), comment: rgb(0x948577), word: rgb(0xfc7161), string: rgb(0xb8bb26), number: rgb(0xd3869b), call: rgb(0xfabd2f),
    } },
    Palette { id: "tokyo-night", name: "Tokyo Night", dark: true, colors: Colors {
        panel: rgb(0x1a1b26), side: rgb(0x181822), text: rgb(0xc0caf5), bright: rgb(0xc0caf5), muted: rgb(0x959cbf), dim: rgb(0x6d728e), line: rgb(0x303241), accent: rgb(0x7aa2f7),
        code: rgb(0x24283b), highlight: rgb(0x5f5231), window: rgb(0x22232e), hover: rgb(0x242431), active: rgb(0x303140), selection: rgb(0x3d4c71), grid: rgb(0x4c5064),
        heads: [rgb(0xbb9af7), rgb(0x7aa2f7), rgb(0x7dcfff), rgb(0x9ece6a), rgb(0xe0af68), rgb(0xf7768e)],
        written: rgb(0xa9b1d6), comment: rgb(0x6e759a), word: rgb(0xbb9af7), string: rgb(0x9ece6a), number: rgb(0xff9e64), call: rgb(0x7aa2f7),
    } },
    Palette { id: "solarized-dark", name: "Solarized Dark", dark: true, colors: Colors {
        panel: rgb(0x002b36), side: rgb(0x00242e), text: rgb(0x94a3a5), bright: rgb(0xa2aeae), muted: rgb(0x7f9396), dim: rgb(0x5c767c), line: rgb(0x133b44), accent: rgb(0x268bd2),
        code: rgb(0x073642), highlight: rgb(0x2e4839), window: rgb(0x09323d), hover: rgb(0x0a2d36), active: rgb(0x15363f), selection: rgb(0x0e4e6e), grid: rgb(0x2d4f57),
        heads: [rgb(0xe25754), rgb(0xd26437), rgb(0xb58900), rgb(0x859900), rgb(0x2aa198), rgb(0x268bd2)],
        written: rgb(0x9eacad), comment: rgb(0x6f8288), word: rgb(0x8a9d0a), string: rgb(0x2ea39a), number: rgb(0xdf6ea5), call: rgb(0xb88e0a),
    } },
    Palette { id: "ayu-mirage", name: "Ayu Mirage", dark: true, colors: Colors {
        panel: rgb(0x1f2430), side: rgb(0x1b1f2a), text: rgb(0xcbccc6), bright: rgb(0xceccc4), muted: rgb(0x9ea09f), dim: rgb(0x75787b), line: rgb(0x353a44), accent: rgb(0xffcc66),
        code: rgb(0x272d38), highlight: rgb(0x625837), window: rgb(0x272c37), hover: rgb(0x272b35), active: rgb(0x343740), selection: rgb(0x706043), grid: rgb(0x53565d),
        heads: [rgb(0xffcc66), rgb(0x73d0ff), rgb(0xbae67e), rgb(0x5ccfe6), rgb(0xffd580), rgb(0xf28779)],
        written: rgb(0xcbccc6), comment: rgb(0x737c87), word: rgb(0xffcc66), string: rgb(0xbae67e), number: rgb(0xffad66), call: rgb(0xffd580),
    } },
    Palette { id: "everforest-dark", name: "Everforest Dark", dark: true, colors: Colors {
        panel: rgb(0x2d353b), side: rgb(0x2a3137), text: rgb(0xd3c6aa), bright: rgb(0xd3c6aa), muted: rgb(0xa8a08d), dim: rgb(0x807e72), line: rgb(0x434849), accent: rgb(0xa7c080),
        code: rgb(0x343f44), highlight: rgb(0x5d593e), window: rgb(0x343c42), hover: rgb(0x363b3f), active: rgb(0x424647), selection: rgb(0x596754), grid: rgb(0x5f605c),
        heads: [rgb(0xe67e80), rgb(0xdbbc7f), rgb(0xa7c080), rgb(0x7fbbb3), rgb(0xd699b6), rgb(0x83c092)],
        written: rgb(0xd3c6aa), comment: rgb(0x859289), word: rgb(0xe88688), string: rgb(0xa7c080), number: rgb(0xd699b6), call: rgb(0x7fbbb3),
    } },
    Palette { id: "rose-pine", name: "Rosé Pine", dark: true, colors: Colors {
        panel: rgb(0x191724), side: rgb(0x161421), text: rgb(0xe0def4), bright: rgb(0xe0def4), muted: rgb(0xacaabe), dim: rgb(0x7c7a8c), line: rgb(0x33313f), accent: rgb(0xc4a7e7),
        code: rgb(0x1f1d2e), highlight: rgb(0x5e5030), window: rgb(0x211f2c), hover: rgb(0x242230), active: rgb(0x32303f), selection: rgb(0x574b6a), grid: rgb(0x555362),
        heads: [rgb(0xc4a7e7), rgb(0xebbcba), rgb(0xf6c177), rgb(0x9ccfd8), rgb(0x46829a), rgb(0xeb6f92)],
        written: rgb(0xe0def4), comment: rgb(0x716d88), word: rgb(0xc4a7e7), string: rgb(0x528aa1), number: rgb(0xf6c177), call: rgb(0xebbcba),
    } },
    Palette { id: "monokai-pro", name: "Monokai Pro", dark: true, colors: Colors {
        panel: rgb(0x2d2a2e), side: rgb(0x272428), text: rgb(0xfcfcfa), bright: rgb(0xfcfcfa), muted: rgb(0xc6c5c5), dim: rgb(0x949394), line: rgb(0x484549), accent: rgb(0xffd866),
        code: rgb(0x403e41), highlight: rgb(0x6c5c36), window: rgb(0x343135), hover: rgb(0x363337), active: rgb(0x454245), selection: rgb(0x796942), grid: rgb(0x6b696b),
        heads: [rgb(0xff6188), rgb(0xffd866), rgb(0xa9dc76), rgb(0x78dce8), rgb(0xab9df2), rgb(0xfc9867)],
        written: rgb(0xfcfcfa), comment: rgb(0x918f91), word: rgb(0xff7799), string: rgb(0xa9dc76), number: rgb(0xab9df2), call: rgb(0xffd866),
    } },
    Palette { id: "palenight", name: "Palenight", dark: true, colors: Colors {
        panel: rgb(0x292d3e), side: rgb(0x252939), text: rgb(0xa6accd), bright: rgb(0xadb3d1), muted: rgb(0x8f94af), dim: rgb(0x71758d), line: rgb(0x393e51), accent: rgb(0x82aaff),
        code: rgb(0x32374d), highlight: rgb(0x4f4a40), window: rgb(0x303445), hover: rgb(0x2e3243), active: rgb(0x373b4e), selection: rgb(0x495a83), grid: rgb(0x4e5369),
        heads: [rgb(0xc792ea), rgb(0x82aaff), rgb(0xc3e88d), rgb(0x89ddff), rgb(0xf78c6c), rgb(0xff5370)],
        written: rgb(0xabb1d0), comment: rgb(0x7f85a6), word: rgb(0xc792ea), string: rgb(0xc3e88d), number: rgb(0xf78c6c), call: rgb(0x82aaff),
    } },
    Palette { id: "kanagawa", name: "Kanagawa", dark: true, colors: Colors {
        panel: rgb(0x1f1f28), side: rgb(0x1a1a22), text: rgb(0xdcd7ba), bright: rgb(0xdcd7ba), muted: rgb(0xaba794), dim: rgb(0x7e7b71), line: rgb(0x38373b), accent: rgb(0x7e9cd8),
        code: rgb(0x2a2a37), highlight: rgb(0x625532), window: rgb(0x272730), hover: rgb(0x28272d), active: rgb(0x353437), selection: rgb(0x414c67), grid: rgb(0x585654),
        heads: [rgb(0xcb5b5d), rgb(0xdca561), rgb(0x98bb6c), rgb(0x7fb4ca), rgb(0xd27e99), rgb(0x957fb8)],
        written: rgb(0xdcd7ba), comment: rgb(0x7a7a72), word: rgb(0x9984bb), string: rgb(0x98bb6c), number: rgb(0xd27e99), call: rgb(0x7e9cd8),
    } },
    Palette { id: "synthwave-84", name: "Synthwave ’84", dark: true, colors: Colors {
        panel: rgb(0x262335), side: rgb(0x221e2f), text: rgb(0xffffff), bright: rgb(0xffffff), muted: rgb(0xc7c6ca), dim: rgb(0x92919a), line: rgb(0x42404f), accent: rgb(0xff7edb),
        code: rgb(0x34294a), highlight: rgb(0x67583b), window: rgb(0x2e2b3c), hover: rgb(0x312e3e), active: rgb(0x413e4c), selection: rgb(0x744471), grid: rgb(0x676572),
        heads: [rgb(0xff7edb), rgb(0x36f9f6), rgb(0xfede5d), rgb(0x72f1b8), rgb(0xf97e72), rgb(0xb084eb)],
        written: rgb(0xf8f8f2), comment: rgb(0x848bbd), word: rgb(0xff7edb), string: rgb(0x72f1b8), number: rgb(0xf97e72), call: rgb(0xfede5d),
    } },
    Palette { id: "oxocarbon-dark", name: "Oxocarbon", dark: true, colors: Colors {
        panel: rgb(0x161616), side: rgb(0x111111), text: rgb(0xf2f4f8), bright: rgb(0xf2f4f8), muted: rgb(0xb9babd), dim: rgb(0x848587), line: rgb(0x333333), accent: rgb(0x78a9ff),
        code: rgb(0x262626), highlight: rgb(0x5c4f26), window: rgb(0x1e1e1e), hover: rgb(0x212121), active: rgb(0x303131), selection: rgb(0x394b6a), grid: rgb(0x58595a),
        heads: [rgb(0xee5396), rgb(0x78a9ff), rgb(0x42be65), rgb(0x33b1ff), rgb(0xbe95ff), rgb(0xff7eb6)],
        written: rgb(0xf2f4f8), comment: rgb(0x757575), word: rgb(0xbe95ff), string: rgb(0x42be65), number: rgb(0xff7eb6), call: rgb(0x78a9ff),
    } },
];
