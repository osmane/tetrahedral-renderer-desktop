//! What a compute shader costs on this machine (docs/mimari/zarf-compute.md "4."): a measurement, no part of the
//! viewer. The kernel has the shape of the envelope's row search (`tetra::intersect::envelope`, `Facing::rows`): for a
//! row j of a cut triangle's lattice every axis bounds the cells i that meet a wall piece's envelope from both sides
//! (p − j q, known to ±δ), and the run is the largest lower bound to the smallest upper one. The data are random: the
//! timings stand for the size of the work, not for a scene, and nothing here decides a mesh.
//!
//! The same kernel runs on one CPU thread and on CPU threads kept alive between the frames (f64, as the core computes),
//! and on the GPU: the rows uploaded, the kernel dispatched, the runs copied to a buffer that maps and read back. The
//! GPU's runs are compared with the CPU's in the same arithmetic, and the four bounds bit by bit.
//!
//! `cargo run --release -p tetra-viewer --example compute_probe [vulkan|dx12]...` (both by default; ~40 s).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use bytemuck::{Pod, Zeroable};

/// The axes that bound a row (a facing has at most 31 for a triangle; those that move with the row are fewer).
const AXES: usize = 24;
/// The rows of a facing: one kind of cell of a lattice of 256.
const ROWS: usize = 256;

/// The bounds an axis gives a row j: pl − j q from below, ph − j q from above, both known to ±d.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Axis {
    pl: f32,
    ph: f32,
    q: f32,
    d: f32,
}

/// A row: its facing, its j, and the cells a..=b the triangle has in it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Row {
    facing: u32,
    j: u32,
    a: i32,
    b: i32,
}

/// The cells of a row that may meet (pa..=pb) and those that do (sa..=sb).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, PartialEq, Eq, Default)]
struct Run {
    pa: i32,
    pb: i32,
    sa: i32,
    sb: i32,
}

/// `repeat`: the kernel that many times in each row (the arithmetic without the transfer); `raw`: the bits of the
/// four bounds go out, not the run.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    repeat: u32,
    raw: u32,
    pad: [u32; 2],
}

macro_rules! kernel {
    ($bounds:ident, $run:ident, $t:ty) => {
        /// The four bounds of a row over its axes: lower − δ, lower + δ, upper − δ, upper + δ.
        fn $bounds(axes: &[Axis], row: &Row, repeat: u32) -> [$t; 4] {
            let (mut lm, mut lp, mut hm, mut hp): ($t, $t, $t, $t) = (-3.0e38, -3.0e38, 3.0e38, 3.0e38);
            let base = row.facing as usize * AXES;
            for r in 0..repeat {
                let jf = (row.j + r) as $t;
                for ax in &axes[base..base + AXES] {
                    let (pl, ph, q, d) = (ax.pl as $t, ax.ph as $t, ax.q as $t, ax.d as $t);
                    let (x, y) = (pl - jf * q, ph - jf * q);
                    (lm, lp, hm, hp) = (lm.max(x - d), lp.max(x + d), hm.min(y - d), hp.min(y + d));
                }
            }
            [lm, lp, hm, hp]
        }

        fn $run(axes: &[Axis], row: &Row, repeat: u32) -> Run {
            let [lm, lp, hm, hp] = $bounds(axes, row, repeat);
            let (af, bf) = (row.a as $t, row.b as $t);
            let up = |x: $t| x.ceil().clamp(af - 1.0, bf + 1.0) as i32;
            let down = |x: $t| x.floor().clamp(af - 1.0, bf + 1.0) as i32;
            Run { pa: row.a.max(up(lm)), pb: row.b.min(down(hp)), sa: row.a.max(up(lp)), sb: row.b.min(down(hm)) }
        }
    };
}
kernel!(bounds_f32, run_f32, f32);
kernel!(bounds_f64, run_f64, f64);

/// The kernel above in WGSL, in f32 or f64 (`T`).
const SHADER: &str = r#"
struct Axis { pl: f32, ph: f32, q: f32, d: f32 }
struct Row { facing: u32, j: u32, a: i32, b: i32 }
struct Run { pa: i32, pb: i32, sa: i32, sb: i32 }
struct Params { repeat: u32, raw: u32, pad0: u32, pad1: u32 }
@group(0) @binding(0) var<storage, read> axes: array<Axis>;
@group(0) @binding(1) var<storage, read> rows: array<Row>;
@group(0) @binding(2) var<storage, read_write> runs: array<Run>;
@group(0) @binding(3) var<uniform> params: Params;
const AXES: u32 = 24u;

@compute @workgroup_size(64)
fn run(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= arrayLength(&rows)) { return; }
    let row = rows[i];
    var lm = T(-3.0e38);
    var lp = T(-3.0e38);
    var hm = T(3.0e38);
    var hp = T(3.0e38);
    let base = row.facing * AXES;
    for (var r = 0u; r < params.repeat; r++) {
        let jf = T(row.j + r);
        for (var k = 0u; k < AXES; k++) {
            let ax = axes[base + k];
            let q = T(ax.q);
            let d = T(ax.d);
            let x = T(ax.pl) - jf * q;
            let y = T(ax.ph) - jf * q;
            lm = max(lm, x - d);
            lp = max(lp, x + d);
            hm = min(hm, y - d);
            hp = min(hp, y + d);
        }
    }
    if (params.raw == 1u) {
        runs[i] = Run(bitcast<i32>(f32(lm)), bitcast<i32>(f32(lp)), bitcast<i32>(f32(hm)), bitcast<i32>(f32(hp)));
        return;
    }
    let af = T(row.a);
    let bf = T(row.b);
    let one = T(1.0);
    let pa = max(row.a, i32(clamp(ceil(lm), af - one, bf + one)));
    let pb = min(row.b, i32(clamp(floor(hp), af - one, bf + one)));
    let sa = max(row.a, i32(clamp(ceil(lp), af - one, bf + one)));
    let sb = min(row.b, i32(clamp(floor(hm), af - one, bf + one)));
    runs[i] = Run(pa, pb, sa, sb);
}
"#;

/// A small generator (xorshift64*): the data are the same in every run.
struct Random(u64);

impl Random {
    fn unit(&mut self) -> f32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// `n` rows in facings of `ROWS` rows, and the facings' axes; δ is the bound of the core's filter with the f32 epsilon,
/// 4 ε (|p| + n |q|).
fn data(n: usize) -> (Vec<Axis>, Vec<Row>) {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let lattice = ROWS as f32;
    let axes = (0..n.div_ceil(ROWS) * AXES)
        .map(|_| {
            let pl = (random.unit() - 0.5) * lattice;
            let ph = pl + random.unit() * lattice;
            let q = (random.unit() - 0.5) * 4.0;
            Axis { pl, ph, q, d: 4.0 * f32::EPSILON * (pl.abs().max(ph.abs()) + lattice * q.abs()) }
        })
        .collect();
    let rows = (0..n).map(|r| Row { facing: (r / ROWS) as u32, j: (r % ROWS) as u32, a: 0, b: (ROWS - 1 - r % ROWS) as i32 }).collect();
    (axes, rows)
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

/// The rounds of a measurement: more for a short one.
fn rounds(n: usize, repeat: u32) -> usize {
    (40_000_000 / (n * repeat as usize).max(1)).clamp(7, 400)
}

/// The kernel on `threads` CPU threads in f64, a frame at a time: (median, least) ms of a frame. The threads are kept
/// alive between the frames and asleep when one starts (a core frame is milliseconds after the last): a frame wakes
/// them, the caller works on its own share and spins until they are done. Each thread keeps the runs of its share.
fn cpu(axes: &[Axis], rows: &[Row], threads: usize, repeat: u32) -> (f64, f64) {
    let share = |k: usize| &rows[k * rows.len() / threads..(k + 1) * rows.len() / threads];
    let work = |rows: &[Row], out: &mut Vec<Run>| {
        out.clear();
        out.extend(rows.iter().map(|row| run_f64(axes, row, repeat)));
        std::hint::black_box(&out);
    };
    // (the frame's number, the end of the measurement), and the workers still in the frame.
    let (frame, wake, left) = (Mutex::new((0u64, false)), Condvar::new(), AtomicUsize::new(0));
    let frames = rounds(rows.len(), repeat);
    let mut samples = Vec::with_capacity(frames);
    std::thread::scope(|scope| {
        for k in 1..threads {
            let (frame, wake, left, work, rows) = (&frame, &wake, &left, &work, share(k));
            scope.spawn(move || {
                let mut out = Vec::with_capacity(rows.len());
                let mut seen = 0;
                loop {
                    {
                        let mut now = frame.lock().unwrap();
                        while now.0 == seen && !now.1 {
                            now = wake.wait(now).unwrap();
                        }
                        if now.1 {
                            return;
                        }
                        seen = now.0;
                    }
                    work(rows, &mut out);
                    left.fetch_sub(1, Ordering::Release);
                }
            });
        }
        let mut out = Vec::with_capacity(share(0).len());
        for round in 0..frames + 2 {
            if threads > 1 {
                std::thread::sleep(Duration::from_millis(2));
            }
            let t = Instant::now();
            left.store(threads - 1, Ordering::Release);
            frame.lock().unwrap().0 += 1;
            wake.notify_all();
            work(share(0), &mut out);
            while left.load(Ordering::Acquire) != 0 {
                std::hint::spin_loop();
            }
            if round >= 2 {
                samples.push(ms(t));
            }
        }
        frame.lock().unwrap().1 = true;
        wake.notify_all();
    });
    samples.sort_by(f64::total_cmp);
    (samples[samples.len() / 2], samples[0])
}

/// Runs a future of wgpu to its end (as `tetra_viewer`'s `gpu.rs`).
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
        std::thread::yield_now();
    }
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    double: bool,
}

/// A round trip, ms: all of it (median and least), and the median's parts: the upload and the submit, the wait for
/// the result, the copy out of the mapping.
struct Trip {
    total: f64,
    least: f64,
    submit: f64,
    wait: f64,
    read: f64,
}

impl Gpu {
    /// The adapter of a backend, with the wide types its shaders have.
    fn new(backends: wgpu::Backends) -> Option<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends, ..wgpu::InstanceDescriptor::new_without_display_handle() });
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .ok()?;
        let (info, has, limits) = (adapter.get_info(), adapter.features(), adapter.limits());
        println!("adapter: {} | {:?} | driver {} {}", info.name, info.backend, info.driver, info.driver_info);
        println!("  in shaders: f64 {}, i64 {}, f16 {}", has.contains(wgpu::Features::SHADER_F64), has.contains(wgpu::Features::SHADER_INT64), has.contains(wgpu::Features::SHADER_F16));
        println!(
            "  limits: buffer {} MB, storage binding {} MB, workgroups a dimension {}",
            limits.max_buffer_size >> 20,
            limits.max_storage_buffer_binding_size >> 20,
            limits.max_compute_workgroups_per_dimension
        );
        let double = has.contains(wgpu::Features::SHADER_F64);
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("compute probe"),
            required_features: has & wgpu::Features::SHADER_F64,
            required_limits: limits,
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .ok()?;
        Some(Gpu { device, queue, double })
    }

    fn pipeline(&self, float: &str) -> wgpu::ComputePipeline {
        let source = format!("alias T = {float};\n{SHADER}");
        let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(float), source: wgpu::ShaderSource::Wgsl(source.into()) });
        self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(float),
            layout: None,
            module: &module,
            entry_point: Some("run"),
            compilation_options: Default::default(),
            cache: None,
        })
    }

    /// The kernel on the GPU, `frames` times after three unmeasured ones. The buffers, the pipeline and the bind group
    /// are made once, as an application would; a frame uploads the axes and the rows and reads all the runs back.
    fn runs(&self, pipeline: &wgpu::ComputePipeline, axes: &[Axis], rows: &[Row], out: &mut [Run], params: Params, frames: usize) -> Trip {
        let buffer = |label: &str, size: usize, usage: wgpu::BufferUsages| self.device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: size as u64, usage, mapped_at_creation: false });
        let bytes = std::mem::size_of_val(out);
        let axes_buffer = buffer("axes", std::mem::size_of_val(axes), wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        let rows_buffer = buffer("rows", std::mem::size_of_val(rows), wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        let runs_buffer = buffer("runs", bytes, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let read_buffer = buffer("read", bytes, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        let params_buffer = buffer("params", std::mem::size_of::<Params>(), wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        self.queue.write_buffer(&params_buffer, 0, bytemuck::bytes_of(&params));
        fn entry(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry { binding, resource: buffer.as_entire_binding() }
        }
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rows"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[entry(0, &axes_buffer), entry(1, &rows_buffer), entry(2, &runs_buffer), entry(3, &params_buffer)],
        });
        let mut samples: Vec<[f64; 4]> = Vec::with_capacity(frames);
        for frame in 0..frames + 3 {
            let t = Instant::now();
            self.queue.write_buffer(&axes_buffer, 0, bytemuck::cast_slice(axes));
            self.queue.write_buffer(&rows_buffer, 0, bytemuck::cast_slice(rows));
            let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: None, timestamp_writes: None });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups((rows.len() as u32).div_ceil(64), 1, 1);
            }
            encoder.copy_buffer_to_buffer(&runs_buffer, 0, &read_buffer, 0, bytes as u64);
            self.queue.submit([encoder.finish()]);
            let submit = ms(t);
            let slice = read_buffer.slice(..);
            slice.map_async(wgpu::MapMode::Read, |_| {});
            self.device.poll(wgpu::PollType::wait_indefinitely()).expect("the device answers");
            let wait = ms(t);
            bytemuck::cast_slice_mut::<Run, u8>(out).copy_from_slice(&slice.get_mapped_range().expect("the result maps"));
            read_buffer.unmap();
            let total = ms(t);
            if frame >= 3 {
                samples.push([total, submit, wait - submit, total - wait]);
            }
        }
        samples.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let middle = samples[samples.len() / 2];
        Trip { total: middle[0], least: samples[0][0], submit: middle[1], wait: middle[2], read: middle[3] }
    }
}

fn main() {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let backends = [("vulkan", wgpu::Backends::VULKAN), ("dx12", wgpu::Backends::DX12)].into_iter().filter(|(name, _)| wanted.is_empty() || wanted.iter().any(|w| w == name));
    let sizes = [64usize, 1_536, 6_144, 61_440, 245_760, 1_000_192, 4_000_000];
    let (plain, raw, heavy) = (Params { repeat: 1, raw: 0, pad: [0; 2] }, Params { repeat: 1, raw: 1, pad: [0; 2] }, Params { repeat: 64, raw: 0, pad: [0; 2] });
    let large = 1_000_192;

    println!("the row kernel: {AXES} axes a row, {ROWS} rows a facing; ms, median (least)");
    println!("\nCPU, f64: rows | 1 thread | 6 threads | 12 threads | ns a row on 1 thread");
    for &n in &sizes {
        let (axes, rows) = data(n);
        let [one, six, twelve] = [1, 6, 12].map(|threads| cpu(&axes, &rows, threads, 1));
        println!("{n:>9} | {:.4} ({:.4}) | {:.4} ({:.4}) | {:.4} ({:.4}) | {:.1}", one.0, one.1, six.0, six.1, twelve.0, twelve.1, 1e6 * one.0 / n as f64);
    }
    let (axes, rows) = data(large);
    let [one, twelve] = [1, 12].map(|threads| cpu(&axes, &rows, threads, heavy.repeat).0);
    println!("the kernel {} times a row, {large} rows (the arithmetic without the transfer): 1 thread {one:.0} ms, 12 threads {twelve:.0} ms", heavy.repeat);

    for (name, backend) in backends {
        println!();
        let Some(gpu) = Gpu::new(backend) else {
            println!("{name}: no adapter");
            continue;
        };
        let single = gpu.pipeline("f32");
        println!("GPU, f32, {name}: rows | round trip | upload and submit | wait | read back | runs that are the CPU's in f32 | rows whose bounds are bit by bit");
        for &n in &sizes {
            let (axes, rows) = data(n);
            let mut out = vec![Run::default(); n];
            let trip = gpu.runs(&single, &axes, &rows, &mut out, plain, rounds(n, 1).min(60));
            let same = rows.iter().zip(&out).filter(|(row, run)| run_f32(&axes, row, 1) == **run).count();
            gpu.runs(&single, &axes, &rows, &mut out, raw, 1);
            let bits = rows.iter().zip(&out).filter(|(row, r)| bounds_f32(&axes, row, 1).map(|x| x.to_bits() as i32) == [r.pa, r.pb, r.sa, r.sb]).count();
            println!("{n:>9} | {:.3} ({:.3}) | {:.3} | {:.3} | {:.3} | {same} | {bits}", trip.total, trip.least, trip.submit, trip.wait, trip.read);
        }
        let mut out = vec![Run::default(); large];
        let trip = gpu.runs(&single, &axes, &rows, &mut out, heavy, 7);
        println!("the kernel {} times a row, {large} rows: f32 round trip {:.1} ms (wait {:.1})", heavy.repeat, trip.total, trip.wait);
        if gpu.double {
            let double = gpu.pipeline("f64");
            let once = gpu.runs(&double, &axes, &rows, &mut out, plain, 7);
            let same = rows.iter().zip(&out).filter(|(row, run)| run_f64(&axes, row, 1) == **run).count();
            let trip = gpu.runs(&double, &axes, &rows, &mut out, heavy, 7);
            println!("  f64: round trip {:.1} ms (wait {:.1}); once a row {:.2} ms, runs that are the CPU's in f64: {same} of {large}", trip.total, trip.wait, once.total);
        } else {
            println!("  f64: this backend's shaders have none");
        }
    }
}
