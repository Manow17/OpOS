//! The layer's tests, over [`null`](crate::null). They need nothing but the
//! library itself, so that the same ones run in `cargo test` over plain
//! memory and in OpOS over `\Device\Gpu`: a program with the feature `suite`
//! calls [`tests`]. A test that fails panics.

mod chains;
mod lifetime;
mod queues;
mod rig;
mod rules;
mod shaders;

#[cfg(test)]
pub(crate) use rig::Random;

use alloc::sync::Arc;
use opos_gputypes::backend::System;

/// Makes the system a test runs over, a new device of it each time.
pub type Make = fn() -> Arc<dyn System>;

pub type Test = fn(Make);

/// Every test, with its name.
pub fn tests() -> &'static [(&'static str, Test)] {
    &[
        ("rules_good", rules::good),
        ("rules_broken", rules::broken),
        ("rules_barriers", rules::barriers),
        ("rules_depth", rules::depth),
        ("rules_sizes", rules::sizes),
        ("rules_root_writes", rules::root_writes),
        ("rules_queues", rules::queues),
        ("rules_random", rules::random),
        ("rules_random_descriptions", rules::random_descriptions),
        ("lifetime_held", lifetime::held),
        ("lifetime_not_held", lifetime::not_held),
        ("lifetime_views", lifetime::views),
        ("lifetime_outlives_the_device", lifetime::outlives),
        ("lifetime_random", lifetime::random),
        ("lifetime_threads", lifetime::threads),
        ("queues_in_order", queues::in_order),
        ("queues_wait_for_each_other", queues::each_other),
        ("queues_dropped", queues::dropped),
        ("queues_left_behind", queues::left_behind),
        ("queues_refused", queues::refused),
        ("queues_lost", queues::lost),
        ("queues_lost_at_work", queues::lost_at_work),
        ("fences", queues::fences),
        ("memory_shared", lifetime::shared),
        ("memory_given_back", lifetime::given_back),
        ("chains", chains::turns),
    ]
}

/// The software adapter's system in OpOS.
#[cfg(not(any(test, feature = "host")))]
pub fn system() -> Arc<dyn System> {
    use opos_winabi::gpu::KIND_SOFTWARE;
    let adapter = crate::adapters().into_iter().find(|a| a.kind == KIND_SOFTWARE).expect("the software adapter");
    crate::system::open(adapter.id).expect("opening the software adapter").0
}

/// The suite on the host. Pipelines need piece 5's check of shaders.
#[cfg(test)]
mod host {
    fn run(name: &str) {
        let test = super::tests().iter().find(|t| t.0 == name).unwrap().1;
        test(crate::host::system);
    }

    #[test]
    fn all_are_here() {
        for (name, _) in super::tests() {
            assert!(include_str!("mod.rs").contains(&std::format!("fn {name}() {{\n        run(\"{name}\");")), "{name}");
        }
    }

    #[test]
    #[ignore = "waits: 5"]
    fn rules_good() {
        run("rules_good");
    }

    #[test]
    #[ignore = "waits: 5"]
    fn rules_broken() {
        run("rules_broken");
    }

    #[test]
    #[ignore = "waits: 5"]
    fn rules_barriers() {
        run("rules_barriers");
    }

    #[test]
    #[ignore = "waits: 5"]
    fn rules_depth() {
        run("rules_depth");
    }

    #[test]
    #[ignore = "waits: 5"]
    fn rules_sizes() {
        run("rules_sizes");
    }

    #[test]
    #[ignore = "waits: 5"]
    fn rules_root_writes() {
        run("rules_root_writes");
    }

    #[test]
    #[ignore = "waits: 5"]
    fn rules_queues() {
        run("rules_queues");
    }

    #[test]
    #[ignore = "waits: 5"]
    fn rules_random() {
        run("rules_random");
    }

    #[test]
    #[ignore = "waits: 5"]
    fn rules_random_descriptions() {
        run("rules_random_descriptions");
    }

    #[test]
    #[ignore = "waits: 5"]
    fn lifetime_held() {
        run("lifetime_held");
    }

    #[test]
    fn lifetime_not_held() {
        run("lifetime_not_held");
    }

    #[test]
    #[ignore = "waits: 5"]
    fn lifetime_views() {
        run("lifetime_views");
    }

    #[test]
    fn lifetime_outlives_the_device() {
        run("lifetime_outlives_the_device");
    }

    #[test]
    fn lifetime_random() {
        run("lifetime_random");
    }

    #[test]
    #[ignore = "waits: 5"]
    fn lifetime_threads() {
        run("lifetime_threads");
    }

    #[test]
    #[ignore = "waits: 5"]
    fn queues_in_order() {
        run("queues_in_order");
    }

    #[test]
    fn queues_wait_for_each_other() {
        run("queues_wait_for_each_other");
    }

    #[test]
    fn queues_dropped() {
        run("queues_dropped");
    }

    #[test]
    fn queues_left_behind() {
        run("queues_left_behind");
    }

    #[test]
    fn queues_refused() {
        run("queues_refused");
    }

    #[test]
    #[ignore = "waits: 5"]
    fn queues_lost() {
        run("queues_lost");
    }

    #[test]
    fn queues_lost_at_work() {
        run("queues_lost_at_work");
    }

    #[test]
    fn fences() {
        run("fences");
    }

    #[test]
    fn memory_shared() {
        run("memory_shared");
    }

    #[test]
    fn memory_given_back() {
        run("memory_given_back");
    }

    #[test]
    fn chains() {
        run("chains");
    }
}
