//! Manual performance probe over the ordinary captured UR5e execution path.
//! Capture and startup are excluded; timings are observations, never CI assertions.
use super::*;

#[test]
#[ignore = "Manual wall-clock assessment; run without concurrent builds"]
fn ur5e_performance_assessment() {
    use std::{hint::black_box, io::Write};
    let mut output = std::io::stdout().lock();
    let repo = crate::test_data::path("");
    let prepared = Prepared::capture(
        &repo.join("examples/robotics/ur5e-workcell/scene.xml"),
        &AtomicBool::new(false),
    )
    .unwrap();
    writeln!(
        output,
        "PERF config bodies={} constraints={} hosts={} drivers={} step_ns={}",
        prepared.graph.bodies.len(),
        prepared.graph.constraints.len(),
        prepared.powered.hosts.len(),
        prepared
            .powered
            .hosts
            .values()
            .map(|h| h.slots.len())
            .sum::<usize>(),
        prepared.environment.step_ns
    )
    .unwrap();
    for (trial, solver) in [
        crate::source::SolverQuality::Standard,
        crate::source::SolverQuality::High,
    ]
    .into_iter()
    .enumerate()
    {
        let mut profile = (*prepared).clone();
        profile.environment.solver = solver;
        let mut sim = Simulation::new(Arc::new(profile), RunGeneration::INITIAL).unwrap();
        for _ in 0..100 {
            sim.step().unwrap();
        }
        let mut times = Vec::new();
        let mut callbacks = 0u64;
        let start = Instant::now();
        for _ in 0..1000 {
            let tick = Instant::now();
            sim.step().unwrap();
            times.push(tick.elapsed().as_nanos());
            callbacks += sim
                .powered
                .observation
                .computing
                .values()
                .map(|c| c.callbacks)
                .sum::<u64>();
            assert!(sim.powered.observation.host_faults.is_empty());
        }
        let wall = start.elapsed().as_secs_f64();
        let overdue = times.iter().filter(|&&ns| ns > 2_000_000).count();
        times.sort_unstable();
        writeln!(output,
            "PERF full solver={} trial={trial} steps=1000 wall_s={wall:.6} realtime_factor={:.3} callbacks={callbacks} steps_over_2ms={overdue} p50_us={:.3} p95_us={:.3} p99_us={:.3} max_us={:.3}",
            solver.label(),
            2.0 / wall,
            times[500] as f64 / 1000.,
            times[950] as f64 / 1000.,
            times[990] as f64 / 1000.,
            times[999] as f64 / 1000.
        ).unwrap();
        for contacts in [false, true] {
            let start = Instant::now();
            for _ in 0..1000 {
                black_box(if contacts {
                    sim.visual_observation()
                } else {
                    sim.observation()
                });
            }
            writeln!(
                output,
                "PERF snapshot solver={} contacts={contacts} copies=1000 total_ms={:.3}",
                solver.label(),
                start.elapsed().as_secs_f64() * 1000.,
            )
            .unwrap();
        }
        let start = Instant::now();
        let mut physics = Vec::with_capacity(1000);
        for _ in 0..1000 {
            let step = Instant::now();
            sim.world.step();
            physics.push(step.elapsed().as_nanos());
        }
        let total_ms = start.elapsed().as_secs_f64() * 1000.;
        physics.sort_unstable();
        writeln!(
            output,
            "PERF physics trial={trial} steps=1000 total_ms={total_ms:.3} p50_us={:.3} p95_us={:.3}",
            physics[500] as f64 / 1000.,
            physics[950] as f64 / 1000.,
        )
        .unwrap();
    }
    for pacing in [Pacing::Realtime, Pacing::Fast] {
        let worker = Worker::new();
        let simulation = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
        worker.send(Command::Pacing(pacing)).unwrap();
        worker
            .send(Command::Adopt(Ok(Box::new(simulation))))
            .unwrap();
        // Wait for adoption and a real warm-up interval. A sleeping host does not
        // guarantee the worker has published any simulated time yet.
        let deadline = Instant::now() + Duration::from_secs(10);
        let first = loop {
            let state = worker.read();
            assert!(state.error.is_none(), "{:?}", state.error);
            if let Some(obs) = state.observation
                && obs.time_ns >= 200_000_000
            {
                assert!(obs.powered.host_faults.is_empty());
                break obs.time_ns;
            }
            assert!(
                Instant::now() < deadline,
                "No warm worker in {:?}",
                state.mode
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        let start = Instant::now();
        std::thread::sleep(Duration::from_secs(2));
        let state = worker.read();
        assert_eq!(state.mode, Mode::Running, "{:?}", state.error);
        let last = state.observation.unwrap();
        assert!(last.powered.host_faults.is_empty() && last.time_ns > first);
        let logical_s = (last.time_ns - first) as f64 / 1e9;
        let wall_s = start.elapsed().as_secs_f64();
        writeln!(
            output,
            "PERF worker pacing={pacing:?} logical_s={logical_s:.6} wall_s={wall_s:.6} ratio={:.3}",
            logical_s / wall_s
        )
        .unwrap();
    }
}

#[test]
#[ignore = "Local comparison of Rapier contact clustering on the CAD asphalt track"]
fn benchmark_asphalt_contact_clustering() {
    use phoxal::model::identity::ObjectId;
    use std::io::Write;

    let mut output = std::io::stdout().lock();

    let repo = crate::test_data::path("");
    let prepared = Prepared::capture(
        &repo.join("examples/motion-and-contact/terrain-traverse/asphalt.scene.xml"),
        &AtomicBool::new(false),
    )
    .unwrap();
    let terrain = prepared
        .graph
        .bodies
        .keys()
        .find(|address| address.object.as_str() == "deck")
        .unwrap();
    let triangles =
        mechanics::terrain_triangle_count(&prepared.assets[&prepared.asset_bindings[terrain]]);
    let material = crate::source::ResolvedMaterial::default();
    for clustering in [false, true] {
        let mut run = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
        run.world.integration_parameters.contact_clustering = clustering;
        let track = *run.world.bodies[run.bodies[terrain].body].position();
        let mut loads = Vec::new();
        for x in 0..8 {
            for y in 0..5 {
                let position = track
                    * Vector::new(
                        0.15 + 0.17 * f64::from(x),
                        -0.20 + 0.1 * f64::from(y),
                        0.029,
                    );
                let (body, collider) = run.world.insert(
                    RigidBodyBuilder::dynamic().translation(position),
                    ColliderBuilder::cuboid(0.03, 0.03, 0.03),
                );
                let address = Address {
                    scope: Vec::new(),
                    object: ObjectId::new(format!("load_{x}_{y}")).unwrap(),
                };
                run.contact_surfaces.insert(
                    collider,
                    contacts::Surface::solid(address, 0, None, material.clone()),
                );
                loads.push(body);
            }
        }
        for _ in 0..50 {
            run.step().unwrap();
        }
        let mut samples = Vec::new();
        for _ in 0..300 {
            let start = Instant::now();
            run.step().unwrap();
            samples.push(start.elapsed().as_micros());
        }
        let minimum_height = loads
            .into_iter()
            .map(|body| (track.inverse() * run.world.bodies[body].translation()).z)
            .fold(f64::INFINITY, f64::min);
        let pairs = run
            .world
            .contact_pairs()
            .filter(|pair| pair.has_any_active_contact())
            .count();
        samples.sort_unstable();
        writeln!(
            output,
            "{triangles} triangles, {pairs} active pairs, clustering {clustering}: median {} µs, p95 {} µs, minimum load height {minimum_height:.4} m",
            samples[samples.len() / 2], samples[samples.len() * 95 / 100],
        ).unwrap();
        assert!(pairs >= 35 && minimum_height > 0.015);
    }
}
