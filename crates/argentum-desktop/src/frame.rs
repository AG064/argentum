// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The frame of the window. The bars at its top move it and hold our own buttons. Where
//! the system draws no edge, as on Linux with Wayland, the edge and its shadow are drawn
//! here too.

use std::cell::Cell;

use gpui::{
    AnyElement, App, BoxShadow, Decorations, Div, Edges, Hsla, InteractiveElement, MouseButton,
    Pixels, Point, ResizeEdge, Role, Size, Tiling, Window, WindowControlArea, div, point,
    prelude::*, px, size,
};

use crate::{
    icons::icon_alone,
    kit::Named,
    shell::{CloseWindow, HEAD},
    theme::theme,
};

/// How far our own shadow reaches. The window is resized there.
const SHADOW: Pixels = px(10.);
/// How far a press goes before it moves the window.
const SLACK: Pixels = px(3.);

thread_local! {
    /// Where a bar is held.
    static HELD: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
    #[cfg(any(test, feature = "pictures"))]
    static OURS: Cell<bool> = const { Cell::new(false) };
}

/// Tests and pictures show the frame of systems that draw none.
#[cfg(any(test, feature = "pictures"))]
pub fn pretend(ours: bool) {
    OURS.set(ours);
}

/// Whether the last press took hold of the window.
#[cfg(test)]
pub fn held() -> bool {
    HELD.get().is_some()
}

/// The sides that stand at the edge of the screen, where the frame is drawn here.
fn ours(window: &Window) -> Option<Tiling> {
    #[cfg(any(test, feature = "pictures"))]
    if OURS.get() {
        return Some(Tiling::default());
    }
    match window.window_decorations() {
        Decorations::Server => None,
        Decorations::Client { tiling } => Some(tiling),
    }
}

/// How much of the window is shadow on each side.
fn edges(window: &Window) -> Edges<Pixels> {
    let Some(tiling) = ours(window) else {
        return Edges::default();
    };
    let side = |at_the_edge: bool| if at_the_edge { px(0.) } else { SHADOW };
    Edges {
        top: side(tiling.top),
        right: side(tiling.right),
        bottom: side(tiling.bottom),
        left: side(tiling.left),
    }
}

/// The size of what is inside the frame.
pub fn room(window: &Window) -> Size<Pixels> {
    let (whole, edges) = (window.viewport_size(), edges(window));
    size(
        whole.width - edges.left - edges.right,
        whole.height - edges.top - edges.bottom,
    )
}

/// Where the inside of the frame begins.
pub fn corner(window: &Window) -> Point<Pixels> {
    let edges = edges(window);
    point(edges.left, edges.top)
}

/// Puts the frame around everything.
pub fn around(inside: impl IntoElement, window: &mut Window) -> AnyElement {
    if ours(window).is_none() {
        return inside.into_any_element();
    }
    window.set_client_inset(SHADOW);
    let edges = edges(window);
    let shade = |blur, spread, strength| {
        BoxShadow::new(px(0.), px(0.), Hsla::black().opacity(strength))
            .blur_radius(blur)
            .spread_radius(spread)
    };
    div()
        .relative()
        .size_full()
        .pt(edges.top)
        .pr(edges.right)
        .pb(edges.bottom)
        .pl(edges.left)
        .child(
            div()
                .size_full()
                .shadow(vec![
                    shade(SHADOW / 2., px(0.), 0.4),
                    shade(px(0.), px(1.), 0.5),
                ])
                .child(inside),
        )
        .children(handles(edges))
        .into_any_element()
}

/// What the window is resized by.
fn handles(edges: Edges<Pixels>) -> Vec<Div> {
    let (top, right) = (edges.top > px(0.), edges.right > px(0.));
    let (bottom, left) = (edges.bottom > px(0.), edges.left > px(0.));
    let one = |edge: ResizeEdge| {
        div()
            .absolute()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                window.start_window_resize(edge);
                cx.stop_propagation();
            })
    };
    let mut all = Vec::new();
    if top {
        let edge = one(ResizeEdge::Top).top_0().h(SHADOW);
        all.push(edge.left(edges.left).right(edges.right).cursor_ns_resize());
    }
    if bottom {
        let edge = one(ResizeEdge::Bottom).bottom_0().h(SHADOW);
        all.push(edge.left(edges.left).right(edges.right).cursor_ns_resize());
    }
    if left {
        let edge = one(ResizeEdge::Left).left_0().w(SHADOW);
        all.push(edge.top(edges.top).bottom(edges.bottom).cursor_ew_resize());
    }
    if right {
        let edge = one(ResizeEdge::Right).right_0().w(SHADOW);
        all.push(edge.top(edges.top).bottom(edges.bottom).cursor_ew_resize());
    }
    if top && left {
        let edge = one(ResizeEdge::TopLeft).top_0().left_0().size(SHADOW);
        all.push(edge.cursor_nwse_resize());
    }
    if bottom && right {
        let edge = one(ResizeEdge::BottomRight).bottom_0().right_0();
        all.push(edge.size(SHADOW).cursor_nwse_resize());
    }
    if top && right {
        let edge = one(ResizeEdge::TopRight).top_0().right_0().size(SHADOW);
        all.push(edge.cursor_nesw_resize());
    }
    if bottom && left {
        let edge = one(ResizeEdge::BottomLeft).bottom_0().left_0().size(SHADOW);
        all.push(edge.cursor_nesw_resize());
    }
    all
}

/// The bars at the top of the window, and what stands in them.
pub trait Bar: InteractiveElement + Sized {
    /// Moves the window. A double click fills the screen.
    fn moves_window(self) -> Self {
        // Windows does the rest itself in such an area.
        self.window_control_area(WindowControlArea::Drag)
            .on_mouse_down(MouseButton::Left, |event, window, _| {
                let twice = event.click_count == 2;
                HELD.set((!twice).then_some(event.position));
                if twice && ours(window).is_some() {
                    window.zoom_window();
                }
            })
            .on_mouse_up(MouseButton::Left, |_, _, _| HELD.set(None))
            .on_mouse_up_out(MouseButton::Left, |_, _, _| HELD.set(None))
            .on_mouse_move(|event, window, _| {
                let Some(from) = HELD.get() else {
                    return;
                };
                let way = event.position - from;
                if event.pressed_button != Some(MouseButton::Left) {
                    HELD.set(None);
                } else if ours(window).is_some() && way.x.abs().max(way.y.abs()) > SLACK {
                    HELD.set(None);
                    window.start_window_move();
                }
            })
            .on_mouse_down(MouseButton::Right, |event, window, _| {
                if ours(window).is_some() {
                    window.show_window_menu(event.position);
                }
            })
    }

    /// Every control in such a bar needs this. Otherwise a press would take hold of the
    /// window and never become a click.
    fn stands_in_bar(self) -> Self {
        self.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }
}

impl<T: InteractiveElement> Bar for T {}

/// Minimize, maximize and close. Windows handles the presses itself, so snapping the
/// window to a side keeps working.
pub fn window_buttons(window: &Window, cx: &App) -> Div {
    let ours = ours(window).is_some();
    if !ours && !cfg!(windows) {
        return div().w(px(12.));
    }
    let look = theme(cx);
    let one = |id: &'static str, icon: &'static str, label: &'static str, area, hover: Hsla| {
        div()
            .id(id)
            .role(Role::Button)
            .named(label)
            .w(px(46.))
            .h(px(HEAD))
            .flex()
            .items_center()
            .justify_center()
            // The bar behind it would be found first.
            .occlude()
            .window_control_area(area)
            .hover(move |style| style.bg(hover))
            .child(icon_alone(icon, px(15.), look.text_2))
    };
    let can = window.window_controls();
    let max = if window.is_maximized() {
        ("restore", tr!("Restore"))
    } else {
        ("maximize", tr!("Maximize"))
    };
    let min = one(
        "min",
        "minus",
        tr!("Minimize"),
        WindowControlArea::Min,
        look.hover,
    );
    let max = one("max", max.0, max.1, WindowControlArea::Max, look.hover);
    let close = one(
        "close",
        "x",
        tr!("Close"),
        WindowControlArea::Close,
        look.accent,
    );
    let row = div().flex().pl(px(8.));
    if !ours {
        return row.child(min).child(max).child(close);
    }
    row.when(can.minimize, |row| {
        row.child(min.on_click(|_, window, _| window.minimize_window()))
    })
    .when(can.maximize, |row| {
        row.child(max.on_click(|_, window, _| window.zoom_window()))
    })
    .child(close.on_click(|_, window, cx| window.dispatch_action(Box::new(CloseWindow), cx)))
}
