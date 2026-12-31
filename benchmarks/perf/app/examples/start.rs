//! What Rust does between the start of an app and its first frame, phase by phase, and what the app holds after a tour of every
//! screen and back.
//!
//!     cargo run --release --example start [finance|travel|hello] [first|again]     one start, in this process
//!     cargo run --release --example start                                          each of them, nine processes each
//!
//! `first` finds no data of the app. `again` finds what the first start left and opens on the first tab. The Android half of a host: flush, layout and the bytes for
//! Java, with the mock behind the cache that both hosts keep, so `measured` is how often the platform would lay out a text. No view is
//! mounted and nothing is drawn, so this is a part of a cold start and never the whole. Memory is what `heap` says of the process: the
//! bytes and blocks that `malloc` has given out.

#[cfg(any(target_os = "ios", target_os = "android"))]
fn main() {}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [app, start] => host::one(app, start == "first"),
        _ => host::all(),
    }
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
mod host {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use scion_android::pack::flush_frame_batch_with_motion;
    use scion_android::{AndroidFramePacker, EventQueue, StringInterner};
    use scion_core::{MotionEngine, Runtime, Viewport};
    use scion_layout::{GlyphRunCache, LayoutEngine, MockTextMeasurer, TextMeasurer, TextTraits};
    use scion_perf::record::thread_cpu_ns;
    use scion_router::{Route, Router};

    /// The mock, counting what gets past the cache.
    #[derive(Default)]
    struct Platform(u64);

    impl TextMeasurer for Platform {
        fn measure(&mut self, text: &str, size: f32, weight: u16, max: Option<f32>) -> (f32, f32) {
            self.0 += 1;
            MockTextMeasurer::new().measure(text, size, weight, max)
        }
        fn measure_with_traits(&mut self, text: &str, size: f32, weight: u16, traits: TextTraits, max: Option<f32>) -> (f32, f32) {
            self.0 += 1;
            MockTextMeasurer::new().measure_with_traits(text, size, weight, traits, max)
        }
    }

    struct Host {
        rt: Runtime,
        layout: LayoutEngine,
        glyphs: GlyphRunCache,
        platform: Platform,
        packer: AndroidFramePacker,
        strings: StringInterner,
        engine: MotionEngine,
        clock: u64,
    }

    impl Host {
        fn new() -> Self {
            scion_core::native::declare(&scion_android::native::declared());
            scion_layout::motion::set_played(true);
            let viewport = Viewport { width: 402.0, height: 874.0, scale_factor: 3.0, ..Viewport::default() };
            Self {
                rt: Runtime::with_viewport(viewport),
                layout: LayoutEngine::new(),
                glyphs: GlyphRunCache::default(),
                platform: Platform::default(),
                packer: AndroidFramePacker::new(),
                strings: StringInterner::new(),
                engine: MotionEngine::new(),
                clock: 0,
            }
        }

        /// A frame as the host makes it. The bytes that go to Java.
        fn frame(&mut self) -> usize {
            let batch = flush_frame_batch_with_motion(
                &mut self.rt, &mut self.layout, &mut self.glyphs.wrap(&mut self.platform), &mut EventQueue::default(), &mut self.packer,
                Some(&mut self.engine),
            );
            // As the host does, which starts entrances with it.
            let _ = self.packer.take_created();
            for id in self.packer.take_destroyed() {
                self.engine.stop_node(id);
            }
            let mut wire = Vec::new();
            if !batch.is_empty() {
                let ids = self.strings.encode_batch(&batch);
                scion_android::wire::encode_frame(&batch, &ids, &mut wire);
            }
            wire.len()
        }

        /// Two seconds of frames, in which transitions end and screens that were left go away.
        fn settle(&mut self) {
            for _ in 0..125 {
                self.clock += 16;
                self.rt.advance_clock(16);
                let _ = self.frame();
                for request in scion_core::drain_requests() {
                    match request {
                        scion_core::MotionRequest::Play(play) => self.engine.play(play),
                        scion_core::MotionRequest::Cancel(id) => self.engine.cancel(id),
                        scion_core::MotionRequest::Finish(id) => self.engine.finish(id),
                        _ => {}
                    }
                }
                let _ = self.engine.step(0.016);
                let _ = self.rt.end_plays(self.engine.take_ended());
            }
        }

        fn say(&self, what: &str) {
            let (blocks, bytes) = heap();
            println!(
                "holds,{what},nodes={},signals={},heap_kb={},heap_blocks={blocks}",
                self.rt.node_count(), self.rt.signal_count(), bytes / 1024
            );
        }
    }

    /// The blocks and bytes this process has from `malloc`, as `heap` counts them.
    fn heap() -> (u64, u64) {
        let out = Command::new("/usr/bin/heap").args(["-s", &std::process::id().to_string()]).output();
        let text = out.map(|out| String::from_utf8_lossy(&out.stdout).into_owned()).unwrap_or_default();
        // "All zones: 12345 nodes (6789012 bytes)"
        let line = text.lines().find(|line| line.trim_end().starts_with("All zones:") && line.trim_end().ends_with("bytes)")).unwrap_or_default();
        let mut numbers = line.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse::<u64>().ok());
        (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0))
    }

    fn milliseconds(since: u64) -> f64 {
        (thread_cpu_ns() - since) as f64 / 1e6
    }

    /// One start of `app`, and with `SCION_TOUR` its tour. The builder runs as it does in an app.
    pub fn one(app: &str, first: bool) {
        let mut host = Host::new();
        let start = thread_cpu_ns();
        let mut tour: Box<dyn FnMut(&mut Host)> = match app {
            "finance" => {
                use scion_finance::{data::Day, routes::Route as Page, store::{Opened, Store}};
                scion_finance::set_today(Day::new(2026, 12, 12));
                // What the app itself does before it builds: the appearance decides the colours of the whole tree.
                let opened = Opened::read(scion_finance::today());
                let _ = std::hint::black_box(opened.appearance());
                println!("phase,read,{:.3}", milliseconds(start));
                let mut router = None;
                let mut read = 0.0;
                host.rt.build(|cx| {
                    let store = Store::open(cx, opened);
                    if first {
                        // What the next start finds: somebody who is past the introduction, and has no lock.
                        store.update_profile(|profile| (profile.onboarded, profile.lock) = (true, false));
                    }
                    read = milliseconds(start);
                    router = Some(scion_finance::mount(cx, store).router);
                });
                println!("phase,data,{read:.3}");
                let router = router.expect("built");
                Box::new(move |host| {
                    scion_finance::unlock();
                    visit::<Page>(host, router);
                })
            }
            "travel" => {
                use scion_travel::{data::Day, routes::Route as Page, store::{Opened, Store}};
                scion_travel::set_today(Day::new(2026, 12, 12));
                // What the app itself does before it builds: the appearance decides the colours of the whole tree.
                let opened = Opened::read(scion_travel::today());
                let _ = std::hint::black_box(opened.appearance());
                println!("phase,read,{:.3}", milliseconds(start));
                let mut router = None;
                let mut read = 0.0;
                host.rt.build(|cx| {
                    let store = Store::open(cx, opened);
                    if first {
                        store.update_traveller(|traveller| traveller.onboarded = true);
                    }
                    read = milliseconds(start);
                    router = Some(scion_travel::mount(cx, store).router);
                });
                println!("phase,data,{read:.3}");
                let router = router.expect("built");
                Box::new(move |host| {
                    scion_travel::begin();
                    visit::<Page>(host, router);
                })
            }
            _ => {
                let _ = hello_lippie::build_hello_lippie(&mut host.rt);
                Box::new(|host| host.settle())
            }
        };
        let built = milliseconds(start);
        println!("phase,build,{built:.3}");
        let wire = host.frame();
        println!("phase,frame,{:.3}", milliseconds(start) - built);
        let stages = scion_core::devtools::commit_vsync(0, 0, 0, 0);
        println!("stage,flush,{:.3}", f64::from(stages.rust_state_us) / 1e3);
        println!("stage,layout,{:.3}", f64::from(stages.taffy_layout_us) / 1e3);
        println!("stage,encode,{:.3}", f64::from(stages.wire_encode_us) / 1e3);
        println!("count,nodes,{}", host.rt.node_count());
        println!("count,ops,{}", stages.mutation_ops);
        println!("count,measured,{}", host.platform.0);
        println!("count,wire,{wire}");
        if std::env::var_os("SCION_TOUR").is_some() && !first {
            host.settle();
            host.say("start");
            for round in 1..=4 {
                tour(&mut host);
                host.say(&format!("tour {round}"));
            }
            host.layout.give_back();
            host.say("background");
            if let Some(seconds) = std::env::var("SCION_WAIT").ok().and_then(|it| it.parse().ok()) {
                // For `malloc_history`, `heap` or `leaks`.
                std::thread::sleep(std::time::Duration::from_secs(seconds));
            }
        }
    }

    /// Every screen the app declares, one after the other on the first tab, and back.
    fn visit<R: Route + 'static>(host: &mut Host, router: Router<R>) {
        host.settle();
        for fixture in R::every_route() {
            router.push(fixture.route);
            host.settle();
            router.pop_to_root(false);
            host.settle();
        }
    }

    pub fn all() {
        let me = std::env::current_exe().expect("this program");
        let scratch = std::env::temp_dir().join(format!("scion-start-{}", std::process::id()));
        println!("ms of thread CPU, median of 9 processes; counts are the same in each");
        for app in ["hello", "finance", "travel"] {
            for start in ["first", "again"] {
                let mut runs: Vec<Vec<(String, f64)>> = Vec::new();
                for run in 0..9 {
                    let data: PathBuf = scratch.join(format!("{app}-{run}"));
                    let out = start_one(&me, app, start, &data, false);
                    let lines = out.lines().filter_map(|line| {
                        let mut parts = line.splitn(3, ',');
                        let name = format!("{} {}", parts.next()?, parts.next()?);
                        Some((name, parts.next()?.parse().ok()?))
                    });
                    runs.push(lines.collect());
                }
                print!("{app:<8} {start:<6}");
                for at in 0..runs[0].len() {
                    let mut values: Vec<f64> = runs.iter().map(|run| run[at].1).collect();
                    values.sort_by(f64::total_cmp);
                    let name = runs[0][at].0.split(' ').nth(1).unwrap_or_default().to_owned();
                    print!("  {name} {}", (values[values.len() / 2] * 1000.0).round() / 1000.0);
                }
                println!();
            }
            let out = start_one(&me, app, "again", &scratch.join(format!("{app}-0")), true);
            for line in out.lines().filter(|line| line.starts_with("holds")) {
                println!("{app:<8} {}", line.replace(',', "  "));
            }
        }
        let _ = std::fs::remove_dir_all(&scratch);
    }

    fn start_one(me: &Path, app: &str, start: &str, data: &Path, tour: bool) -> String {
        let mut command = Command::new(me);
        command.args([app, start]).env("SCION_APP_DATA_DIR", data);
        if tour {
            command.env("SCION_TOUR", "1");
        }
        let out = command.output().expect("it starts");
        assert!(out.status.success(), "{app} {start}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
}
