//! A Tier 2 plugin's panics in rendering, event handlers and background work are contained:
//! the plugin is turned off with a sentence and GPUI keeps working.

use gpui::{
    AnyElement, AppContext, Context, IntoElement, ParentElement, Render, TestAppContext, Window,
    div,
};
use inline_ui::plugin::{self, Plugin, PluginContext, PluginInfo, Running};

struct Boom {
    panic_in_page: bool,
    clicks: u32,
}

impl Plugin for Boom {
    fn info() -> PluginInfo {
        PluginInfo {
            id: "boom",
            name: "Boom",
            about: "Panics on request.",
        }
    }
    fn new(_ctx: PluginContext, _cx: &mut Context<Self>) -> Self {
        Boom {
            panic_in_page: false,
            clicks: 0,
        }
    }
    fn page(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> AnyElement {
        if self.panic_in_page {
            panic!("page broke");
        }
        div()
            .child(format!("clicked {}", self.clicks))
            .into_any_element()
    }
}

struct Calm;

impl Plugin for Calm {
    fn info() -> PluginInfo {
        PluginInfo {
            id: "calm",
            name: "Calm",
            about: "Never panics.",
        }
    }
    fn new(_ctx: PluginContext, _cx: &mut Context<Self>) -> Self {
        Calm
    }
    fn page(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> AnyElement {
        div().child("fine").into_any_element()
    }
}

/// The host: renders each plugin's page, or the sentence that replaced it.
struct Host {
    plugins: Vec<Box<dyn Running>>,
    said: Vec<String>,
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div();
        self.said.clear();
        for p in &self.plugins {
            match p.page(window, cx) {
                Ok(el) => root = root.child(el),
                Err(why) => self.said.push(format!("{}: {why}", p.info().name)),
            }
        }
        root
    }
}

fn ctx() -> PluginContext {
    let tmp = std::env::temp_dir();
    PluginContext {
        vault: tmp.clone(),
        data: tmp.clone(),
        cache: tmp,
    }
}

#[test]
fn a_panic_in_an_event_handler_is_contained_and_others_keep_drawing() {
    let cx = TestAppContext::single();
    let (boom, calm) = cx.update(|cx| {
        (
            plugin::registration::<Boom>().start(ctx(), cx),
            plugin::registration::<Calm>().start(ctx(), cx),
        )
    });
    let mut cx = cx;
    let (host, vcx) = cx.add_window_view(|_, _| Host {
        plugins: vec![boom, calm],
        said: Vec::new(),
    });
    vcx.run_until_parked();
    assert!(host.read_with(vcx, |h, _| h.said.is_empty()));

    // An event handler made with plugin::listener panics: contained, nothing propagates.
    let entity = vcx.update(|_, cx| cx.new(|cx| Boom::new(ctx(), cx)));
    let handler = vcx.update(|_, cx| {
        entity.update(cx, |_, cx| {
            plugin::listener(cx, |this: &mut Boom, _: &(), _, _| {
                this.clicks += 1;
                panic!("handler broke");
            })
        })
    });
    vcx.update(|window, cx| handler(&(), window, cx));
    let why = plugin::why_stopped("boom").unwrap_or_default();
    assert!(why.contains("handler broke"), "{why}");

    // Once stopped, its page is the sentence, and the other plugin still draws.
    vcx.update(|window, cx| {
        host.update(cx, |_, cx| cx.notify());
        window.refresh();
    });
    vcx.run_until_parked();
    let said = host.read_with(vcx, |h, _| h.said.clone());
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].starts_with("Boom: It stopped working (handler broke)"),
        "{said:?}"
    );

    // GPUI still works: a new entity can be made and updated.
    let n = vcx.update(|_, cx| {
        let e = cx.new(|_| 41u32);
        e.update(cx, |v, _| *v += 1);
        *e.read(cx)
    });
    assert_eq!(n, 42);
}

#[test]
fn a_panic_while_drawing_the_page_is_contained() {
    struct Draws;
    impl Plugin for Draws {
        fn info() -> PluginInfo {
            PluginInfo {
                id: "draws",
                name: "Draws",
                about: "Panics while drawing.",
            }
        }
        fn new(_ctx: PluginContext, _cx: &mut Context<Self>) -> Self {
            Draws
        }
        fn page(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> AnyElement {
            let v: Vec<u8> = Vec::new();
            div().child(format!("{}", v[3])).into_any_element()
        }
    }
    let mut cx = TestAppContext::single();
    let draws = cx.update(|cx| plugin::registration::<Draws>().start(ctx(), cx));
    let (host, vcx) = cx.add_window_view(|_, _| Host {
        plugins: vec![draws],
        said: Vec::new(),
    });
    vcx.run_until_parked();
    let said = host.read_with(vcx, |h, _| h.said.clone());
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("index out of bounds"), "{said:?}");
    // It keeps drawing the sentence on later frames instead of panicking again.
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    assert_eq!(host.read_with(vcx, |h, _| h.said.len()), 1);
}

#[test]
fn a_panic_in_background_work_is_contained() {
    struct Worker {
        result: Option<u32>,
    }
    impl Plugin for Worker {
        fn info() -> PluginInfo {
            PluginInfo {
                id: "worker",
                name: "Worker",
                about: "Works in the background.",
            }
        }
        fn new(_ctx: PluginContext, _cx: &mut Context<Self>) -> Self {
            Worker { result: None }
        }
        fn page(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> AnyElement {
            div().into_any_element()
        }
    }
    let mut cx = TestAppContext::single();
    let worker = cx.update(|cx| cx.new(|cx| Worker::new(ctx(), cx)));
    // Fine work finishes and reaches the plugin.
    cx.update(|cx| {
        worker.update(cx, |_, cx| {
            plugin::background(
                cx,
                || 6 * 7,
                |this: &mut Worker, n, _| this.result = Some(n),
            )
        })
    });
    cx.run_until_parked();
    assert_eq!(worker.read_with(&cx, |w, _| w.result), Some(42));
    // Work that panics never reaches `done`, and the plugin is stopped.
    cx.update(|cx| {
        worker.update(cx, |_, cx| {
            plugin::background(
                cx,
                || -> u32 { panic!("work broke") },
                |this: &mut Worker, n, _| this.result = Some(n),
            )
        })
    });
    cx.run_until_parked();
    assert_eq!(worker.read_with(&cx, |w, _| w.result), Some(42));
    let why = plugin::why_stopped("worker").unwrap_or_default();
    assert!(why.contains("work broke"), "{why}");
}
