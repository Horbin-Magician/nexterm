//! Use the live connection snapshot, including the default port, for decisions.
use super::*;
use crate::tab::TabId;
use nexterm_session::profile::Profile;

pub fn address(user: &str, host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("{user}@[{host}]:{port}")
    } else {
        format!("{user}@{host}:{port}")
    }
}

/// Keep the port visible when the account or IPv6 address must truncate.
pub fn inline(p: &Profile, always_port: bool) -> Div {
    let host = if p.host.contains(':') {
        format!("[{}]", p.host)
    } else {
        p.host.clone()
    };
    row()
        .min_w_0()
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(format!("{}@{host}", p.user)),
        )
        .when(always_port || p.port != 22, |s| {
            s.child(div().flex_shrink_0().child(format!(":{}", p.port)))
        })
}

pub fn full(p: &Profile) -> String {
    address(&p.user, &p.host, p.port)
}

pub fn target(id: TabId, p: &Profile) -> Div {
    col()
        .gap(px(4.))
        .p(px(10.))
        .rounded(px(4.))
        .bg(rgb(BG))
        .flex_shrink_0()
        .child(
            div()
                .text_color(rgb(SUBTLE))
                .child(format!("#{}   {}", id.0, p.name)),
        )
        .child(div().font_family(MONO).child(full(p)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn always_keep_the_port_and_ipv6_boundaries() {
        assert_eq!(
            super::address("测试", "build.test", 22),
            "测试@build.test:22"
        );
        assert_eq!(
            super::address("a", "fe80::abcd", 2201),
            "a@[fe80::abcd]:2201"
        );
    }
}
