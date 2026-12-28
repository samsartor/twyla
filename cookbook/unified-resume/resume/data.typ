// Single source of truth shared by the web portfolio, 1-page PDF resume,
// and extended PDF CV. Entries inspect `version` to tailor their detail level.

#let version = state("version", "resume")

#let profile = (
  name: "Mina Kowalski",
  role: "Robotics & Acoustics Engineer",
  email: "mina@example.com",
  website: "https://example.com/mina",
  location: "Portland, OR",
  summary: [
    Acoustics and embedded systems engineer designing real-time sensor arrays,
    low-latency DSP firmware, and precision cable-driven mechanisms.
  ],
)

#let skills = (
  "Acoustic Beamforming",
  "Embedded Rust & C++",
  "Fixed-Point DSP",
  "Sensor Fusion",
  "Real-Time Firmware",
  "PCB Bring-up",
)

#let pinecrest = (
  kind: "edu",
  title: [Pinecrest Polytechnic],
  start: "Sep 2014",
  end: "May 2020",
  degrees: (
    [M.S. in Acoustic Engineering, #emph[May 2020]],
    [B.S. in Mechanical & Electrical Engineering, #emph[May 2018]],
  ),
  text: context if version.get() == "cv" [
    Graduate researcher in the Sub-Audible Transducer Lab. Thesis developed a
    sparse calibration routine for 24-element MEMS microphone arrays under
    reverberant workshop noise. Coursework covered array signal processing,
    nonlinear control, embedded operating systems, and precision flexure design.
  ] else [
    Thesis on sparse calibration of 24-element MEMS microphone arrays in
    reverberant environments.
  ],
)

#let northbridge = (
  kind: "work",
  title: [Senior Acoustics Engineer],
  employer: [Northbridge Instruments],
  where: [Portland, OR],
  start: "Jun 2023",
  end: none,
  text: context if version.get() == "cv" [
    Lead DSP and firmware architect for handheld industrial acoustic cameras.
    Designed a 64-channel fixed-point delay-and-sum beamformer running at
    48 kHz on a dual-core ARM Cortex-M7, cutting end-to-end display latency
    from 42 ms to 11 ms. Mentored three junior firmware engineers and authored
    the automated anechoic chamber verification suite.
  ] else [
    Lead firmware architect for 64-channel handheld acoustic cameras; cut
    fixed-point beamforming latency from 42 ms to 11 ms on Cortex-M7.
  ],
)

#let kestrel = (
  kind: "work",
  title: [Embedded Robotics Engineer],
  employer: [Kestrel Labs],
  where: [Seattle, WA],
  start: "Jul 2020",
  end: "May 2023",
  text: context if version.get() == "cv" [
    Built closed-loop motor control and IMU sensor-fusion firmware in Rust and
    C++ for autonomous greenhouse inspection drones. Reduced acoustic rotor
    signature by 6 dBA via phase-staggered ESC commutation and custom
    time-synchronized telemetry loggers.
  ] else [
    Developed Rust/C++ motor control and IMU fusion firmware for inspection
    drones; lowered rotor noise by 6 dBA via phase-staggered commutation.
  ],
)

#let echogrid = (
  kind: "project",
  title: [EchoGrid],
  hint: [Beamforming Visualizer],
  url: "https://example.com/echogrid",
  start: "Jan 2025",
  end: none,
  text: context {
    let v = version.get()
    if v == "site" [
      Interactive WebAssembly microphone-array simulator and live acoustic
      heatmap viewer; try dragging virtual transducers to inspect side lobes.
    ] else if v == "cv" [
      Open-source microphone-array simulator compiled from Rust to WebAssembly
      and native desktop targets. Models arbitrary 2D/3D sensor geometries,
      broadband steering vectors, and reverberant room reflections with
      real-time polar plots.
    ] else [
      Rust/WebAssembly microphone-array simulator for real-time broadband
      beamforming and polar-pattern inspection.
    ]
  },
)

#let windlass = (
  kind: "project",
  title: [Windlass],
  hint: [Cable-Robot Planner],
  url: "https://example.com/windlass",
  start: "Mar 2024",
  end: "Nov 2024",
  text: [
    Deterministic fixed-point trajectory planner for 4-cable suspended camera
    rigs, enforcing positive tension limits at 1 kHz control rates.
  ],
)

#let quillbox = (
  kind: "project",
  title: [Quillbox],
  hint: [Impulse Recorder],
  url: "https://example.com/quillbox",
  start: "Aug 2023",
  end: "Feb 2024",
  text: context {
    let v = version.get()
    if v == "site" [
      Pocket-sized logarithmic sine-sweep recorder for capturing room impulse
      responses in workshops, stairwells, and recital halls.
    ] else if v == "cv" [
      Battery-powered hardware and firmware unit for field room-acoustics
      measurement. Generates calibrated sine sweeps, performs on-device
      deconvolution, and exports RT60 decay curves alongside 24-bit WAV files.
    ] else [
      Pocket hardware recorder that measures room impulse responses and
      computes RT60 decay curves on-device.
    ]
  },
)

#let tincan = (
  kind: "project",
  title: [TinCan DSP],
  hint: [No-Std Rust Crate],
  url: "https://example.com/tincan-dsp",
  start: "Nov 2022",
  end: none,
  text: [
    Zero-allocation biquad, FIR, and Goertzel filter bank written in
    `#![no_std]` Rust for resource-constrained microcontrollers.
  ],
)

#let experience = (northbridge, kestrel)
#let projects = (echogrid, windlass, quillbox, tincan)
