# DSP work and peak memory

The [checked bounds](../../tools/dsp_bounds.py) cover 369 production function bodies in [the DSP source tree](../../crates/rusty-air-sdr-dsp/src). Some bodies share identical names and token checksums, leaving 364 distinct keys. The [function register](function-audit.md) records the sites. Changes to a callee, trait implementation, constant or library can change a bound even if the enclosing function still matches its checksum.

Each expression omits the outer O and an additive constant. Peak M counts additional live storage, including allocated output and new retained state. Reused input, previously allocated buffers and returned borrows are excluded. Add retained state to estimate total footprint, counting each allocation once. Vec growth is geometric and can temporarily keep both allocations live. In-place calls that reuse sufficient capacity avoid growth. Clearing, draining or truncating a Vec can preserve its highest capacity. Times include element copies and initialization, with constant allocator bookkeeping, fixed-width arithmetic, ordinary formatting and the built-in f32 and Complex32 Sample implementations. Bounds assume valid sizes, finite rates and positive, representable time steps that advance. Dimensions are local to each section. B counts input samples, Y counts output samples, and T usually counts taps.

## Spectrum, FFT and detection

For RustFFT, PT(N) and PM(N) cover planning work and peak storage including the resulting plans. S is the requested scratch length in complex samples. FT(N) and FM(N) cover execution work and additional space beyond supplied scratch. We use the usual N log N execution cost for power-of-two transforms. Drop covers releasing a replaced plan, assuming no additional heap workspace for release. No timing assumptions about an arbitrary plan search enter these bounds.

| Source and operation | Time | Peak M | Why |
|---|---|---|---|
| [fixed_fft.rs](../../crates/rusty-air-sdr-dsp/src/fixed_fft.rs) new, forward and inverse | PT(N)+S to build, FT(N) to run | PM(N)+S to build, FM(N)+1 to run | N can be any positive length. Two plans share the larger scratch requirement. A mismatched slice returns immediately. |
| [spectrum.rs](../../crates/rusty-air-sdr-dsp/src/spectrum.rs) new and Blackman-Harris window | N+PT(N)+S | N+PM(N)+S | N is a power of two from 256 through 65,536. Ring and transform buffer occupy 16N bytes, window, accumulator, average and raw power another 16N bytes, plus 8S bytes and the plan. Window construction alone is linear in N. |
| Spectrum push, transform and frame | B+X N log N+F N | 1+FM(N) | X counts actual transforms and F completed frames. Each transform windows the ring and accumulates power. Each frame shifts or averages N bins. Accessors borrow in constant time. Taking a dB vector costs N work and memory. Reset and retune take up to N work in place. |
| [zoom.rs](../../crates/rusty-air-sdr-dsp/src/zoom.rs) | Q to build, min(B,Q) to push, N log N per ready frame | Q to build, 1 to push, 1+FM(N) to frame | The ring retains Q complex samples, up to 262,144. The initial transform size is fixed. A size change costs N+S+PT(N)+Drop work and N+S+PM(N) extra space with N ≤ Q. Reading R selected dB bins costs R work and R memory. |
| [station.rs](../../crates/rusty-air-sdr-dsp/src/station.rs) feed and decide | N log N+S per complete feed, N for decide | N+S+FM(N) | N is 4096. Each feed consumes the first full window only. The FFT call supplies no scratch. Every 16 frames the search selects medians in windows of half-width h with stride max(1, floor(h/8)). The total inspected length is linear. The floor copy and centroid also cost at most N. Initialization retains a plan, Hann window, sample buffer and power vector. |

For an unchanged sample rate and fps, Spectrum uses hop = max(1, round(rate/fps)). The transform limit per frame is max(1, floor(min(8,000,000/fps, hop)/N)). A fresh block normally triggers the transform. A filled ring at a hop with no transform yet triggers another path. Account for partial blocks and partial hops across calls. At 6 Msps, 25 fps and N = 65,536 the limit is three transforms per frame, with about 2 MiB of persistent sample and bin arrays before scratch and plan storage.

### Faint-signal search

In [faint.rs](../../crates/rusty-air-sdr-dsp/src/faint.rs), add updates N weighted powers in linear time. State is N f64 values and a few counters regardless of integration duration. Changing the input size can allocate another N values. Reset is linear in place and average allocates N values.

* running_median samples knots every max(1, floor(W/8)) bins with window W. Linear in-place median selection and a forward interpolation sweep cost O(N) combined. The output, knots and temporary window need O(N+W) memory. Here W is at most proportional to N.
* detect builds two prefix arrays. Search widths double, with stride max(1, floor(width/4)). The sum of sampled windows over widths is O(N). Each width computes a median and median absolute deviation by selection. C surviving candidates are sorted by significance. Each may scan up to H already accepted intervals, where H counts accepted intervals before merging. Growing disjoint intervals visits at most a linear number of bins. Sorting, merging and rescoring fit O(N+C log(1+C)+C H).
* mark_spurs indexes A narrow merged peaks by integer centre bin. After merging, centres are at least three bins apart. For each trial pitch s the detector probes up to three adjacent bins per possible tooth or scans A peaks when that is cheaper. Each of two pitches per pair takes O(1 + min(A, N/s)) time. For the jth neighbour of a peak, s is at least 1.5 j. Summing the harmonic series gives O(N + H + A² + N A log(1+A)) work and O(N + H) additional storage. Matched positions reuse one buffer. Once every eligible peak has a witness, no later trial can change the answer. The full detector has O(N) peak M since C and H are O(N). An empty or insufficiently integrated spectrum can return immediately.

## Filters and sample rates

[fir/mod.rs](../../crates/rusty-air-sdr-dsp/src/fir/mod.rs) designs low-pass, real band-pass and complex band-pass taps. A bounded Bessel series, windowing, normalization and modulation cost O(T) work and O(T) peak space. Include the f64 temporary as well as f32 output. Transition-based order selection caps generated taps at 8191. For an explicit length or supplied taps use the actual length before validation. [fir/sinc.rs](../../crates/rusty-air-sdr-dsp/src/fir/sinc.rs) creates exactly max(1,T) Hamming or Blackman coefficients in linear time and space. [fir/rrc.rs](../../crates/rusty-air-sdr-dsp/src/fir/rrc.rs) evaluates one root-raised-cosine value in constant time and space.

| Operation | Time | Peak M | Retained state or reason |
|---|---|---|---|
| FIR construction, real or complex | T | T | Coefficients and mirrored delay of 2T samples. |
| Push delay, read contiguous window | 1 | 1 | Two stores or a borrow. |
| Response, dot product, filtered sample or reset | T | 1 | One tap traversal or history clear. |
| Process B samples | B T | B for output, 1 in place | One dot product per sample, including possible invalid-state reset. |
| FirDecimator process | B+Y T | 1+Y | Every input updates the delay. Only outputs pay for dots. Saved phase affects Y. |

### Multistage resampling

In [resample.rs](../../crates/rusty-air-sdr-dsp/src/resample.rs), D is the integer factor submitted to split_factor, or 1 when skipped. The builder splits floor(in_rate/out_rate + 1e-9) only for values from 2 up to but excluding one million. K counts prime factors with multiplicity. J counts integer stages. Stage i consumes Bi and emits Yi with Ti taps, T = sum(Ti). Bf counts samples reaching the final stage even if that stage only copies them. A fractional stage has P = 128 phase intervals and L taps per phase. Use L = 0 if absent.

* Trial division costs O(sqrt(D)+K), sorting O(K log(1+K)), and repeated grouping scans O(K²). Initialization therefore takes O(1+sqrt(D)+K²+T+P L) work and O(1+K+T+P L) peak M. The fractional prototype has P L+1 taps. Retained state includes all integer filters, (P+1)L phase coefficients and 2L history samples.
* run uses O(1+J+sum(Bi+Yi Ti)+Bf+Y L) work over the executed stages. Polyphase interpolation blends adjacent phases in the dot product. Each overflow clear is chargeable to a failed output. The fractional destination reserves floor(Bf/step)+2 entries, where step is the effective input/output ratio including trim. Allow both the reserve and actual Y. Peak M is O(1+C) for C the largest intermediate or output capacity required. The two alternating scratch vectors can remain allocated between calls.
* Listing stage factors costs J work and space. Trim changes the step in constant time. Reset clears histories in O(1+T+L) time and O(1) additional memory.

[channel/mod.rs](../../crates/rusty-air-sdr-dsp/src/channel/mod.rs) builds the same stages and a G = 64 oscillator table. Retuning regenerates G values in place. Mixing touches B samples. With a first integer stage, ShiftDecimator retains reversed taps and T1−1 samples as well as the original resampler. It appends the mixed input, computes Y1 dots and copies back the tail in O(B+T1+Y1 T1) work. The remaining stages skip stage one. The combined bound adds B+T1 to the full resampling time and peak space above. With no integer stage take T1 = 0. An idle oscillator can then pass the input directly.

## Streaming demodulation and control

| Source | Work, memory and relevant state |
|---|---|
| [biquad.rs](../../crates/rusty-air-sdr-dsp/src/biquad.rs) | Low-pass, high-pass, band-pass and notch design use fixed coefficients. Two delay states give constant work per sample and O(B) block work in place. |
| [demod.rs](../../crates/rusty-air-sdr-dsp/src/demod.rs) | FM phase differences and AM envelope tracking need constant work per sample. SSB shifts down, filters T taps and shifts back up. These three process bodies share a checksum. Use O(B T) time and O(B) output with T = 1 for AM and FM. SSB construction requires O(T) work and memory, reset O(T) work in place. Deemphasis, DC blocking and peak AGC cost O(B) time in place. Squelch measures block power then applies hysteresis in constant space. |
| [live.rs](../../crates/rusty-air-sdr-dsp/src/live.rs) | For this crate's ComplexFir and SsbDemod, T is the larger tap count. R inputs replay to prime a replacement filter. V covers prior history, lane lengths and outstanding samples, including data moved by front drains. Mixing up to two paths with four-point interpolation and a crossfade costs O(1+(B+R)T+V) work, O(1+B+R+V) extra memory. Retain current, pending and changing filter states plus scratch. Input history targets 4096 samples and drains only beyond 125% of that target. The tail keeps four. Other crates' ChannelFilter implementations require their own run, metadata and drop costs. |
| [clock.rs](../../crates/rusty-air-sdr-dsp/src/clock.rs) | Four-point interpolation and alternating midpoint and symbol updates take O(B) work and up to O(B) output. Over two updates the period contributes at least 0.8 nominal and the phase correction subtracts at most 0.5 nominal. Nominal is at least two. The loop therefore makes bounded progress per pair. |
| [condition.rs](../../crates/rusty-air-sdr-dsp/src/condition.rs) and [iq_balance.rs](../../crates/rusty-air-sdr-dsp/src/iq_balance.rs) | Conditioning seeds the DC estimate over at most WHOLE = 32,768 samples and processes groups of eight plus a remainder. IQ balance may seed over a whole block, then accumulates second-difference powers and covariance. Both take O(B) time and constant extra and retained space. |
| [nco.rs](../../crates/rusty-air-sdr-dsp/src/nco.rs), [pll.rs](../../crates/rusty-air-sdr-dsp/src/pll.rs) and [goertzel.rs](../../crates/rusty-air-sdr-dsp/src/goertzel.rs) | Oscillator rotation with periodic normalization, PLL phase and lock updates, and the Goertzel two-state recurrence are O(1) per sample and constant state. Filling, mixing or measuring one tone takes O(B) work. Mixer process copies B values, while process_in_place and tone measurement use constant additional space. |
| [noise.rs](../../crates/rusty-air-sdr-dsp/src/noise.rs) and [util.rs](../../crates/rusty-air-sdr-dsp/src/util.rs) | The generator and paired Gaussian transform take constant work per draw. NoiseSource builds and retains TABLE = 65,536 complex samples, then adds random runs of at most 4096 in O(B) time in place. Power, RMS and sanitation scan B samples in constant space. Scalar dB conversions and one-pole coefficients are constant. |

### Single-carrier timing

[scfront.rs](../../crates/rusty-air-sdr-dsp/src/scfront.rs) uses append-style outputs. A denotes the old destination length in case it must be copied. MixDc computes a starting mean and shifts groups of 64 in O(A+B) work and peak M. Interleaving costs the same. cdot walks T interleaved elements with fixed-width accumulators.

* Each of J ≤ 8 half-band filters stores H = 8 symmetric coefficient pairs and history. The filter appends B samples, computes Y outputs and drains the prefix. Work is O(A+B+H+Y H) with peak M O(A+B+H+Y).
* PolyResampler uses P = 512 phases and L = 16 to 64 taps per phase. Its interleaved coefficient bank costs O(P L) to build and retain. Each call costs O(A+B+L+Y L) time and O(A+B+L+Y) peak M. A ratio change updates a scalar.
* [scfront/symbol_timer.rs](../../crates/rusty-air-sdr-dsp/src/scfront/symbol_timer.rs) builds Q = 256 phases and T = 4 max(2, half_span) taps. Front selects half-spans of 6, 8, 10 or 12. The state costs O(Q T). A symbol requires two dots, gain tracking and a timing correction. A call requires O(A+B+T+Y T) work and O(A+B+T+Y) peak M.
* Front processes 4096-sample chunks. In the register's sum charge Bi+H+Yi H per half-band stage per chunk, L+Zi L per enabled resampler chunk for Zi resampled samples, and T+Si T per timer chunk for Si emitted symbols. The linear sample copies fit these terms plus A+B. Peak M includes A+Y along with C, the combined high-water capacities of scratch and histories across all stages. Front retains both coefficient banks even when it bypasses the resampler.

## Audio cleanup

[cleanup/mod.rs](../../crates/rusty-air-sdr-dsp/src/cleanup/mod.rs) defines the state layouts. [cleanup/settings.rs](../../crates/rusty-air-sdr-dsp/src/cleanup/settings.rs) supplies fixed-size presets, one-pole smoothers, limiting, state-variable filters, biquads and an independent radix-2 FFT. Table initialization creates N bit-reversal entries and N/2 pairs of twiddles in O(N) time and space. Each transform permutes N entries and runs log₂ N layers of N/2 butterflies in place.

[cleanup/profile.rs](../../crates/rusty-air-sdr-dsp/src/cleanup/profile.rs) uses eight built-in profiles, including a fixed list of literal mode matches. With E overrides and a mode of W bytes, BTreeMap lookup and update cost O((1+W) log(E+2)) work. Lookup borrows the key in constant space. Insertion can copy W bytes and split nodes along a tree path, costing O(W+log(E+2)) peak M. The map retains all owned keys and their entries.

### Per-channel costs

In [cleanup/nr.rs](../../crates/rusty-air-sdr-dsp/src/cleanup/nr.rs), N is the spectral reduction window (128 to 1024), U = 6 minima subwindows, M is the notch window (512 to 4096), and S = 4 tracked tones. M here denotes an FFT length within the formulas.

* SpecNr holds O(N U) coefficients, histories, overlap-add and delay arrays. Each tracked frame runs two FFTs and updates per-bin gains. Priming or refreshing the historical minima scans U windows, giving O(N(log N+U)) worst-case work with constant extra space. Tick is otherwise constant. Reset clears O(N) entries.
* AutoNotch holds O(M+S) state. Define AT = M log M + M S + S². The FFT and local peak tests are followed by weakest-candidate replacement and matching up to S tracks against S candidates. Each analysis costs O(AT) time and O(S) stack space. For Fa analyses, add B S work for filtering and smoothing. Both spectral algorithms use half-window hops. FloorTracker updates a fixed four-bucket minimum in constant time and space.

In [cleanup/neural.rs](../../crates/rusty-air-sdr-dsp/src/cleanup/neural.rs), supported rates divide 48 kHz and are at least 8 kHz. Let l = 48000/rate, F = 480, Q = 4096 FIFO entries, m = 8 for interpolation or 0 for unity, and T = 2 m l + 1. D = T+F+d covers local clearing, where d is the dry delay length. InitT and InitM are the external DenoiseState construction cost and peak storage including retained model state. NetT and NetM cover a single external process_frame call.

* Initialization costs O(D+Q+InitT) work and O(D+Q+InitM) peak M. Reset clears local histories and primes F/l FIFO entries in O(D) time.
* Define NT = NetT+F+(F/l) T. Each frame decimates F samples, evaluating the full dot only on retained outputs. Interpolation evaluates at most T useful taps per input plus l loop steps, with l ≤ T. For Fn neural frames the enabled path costs O(D+B T+Fn NT) work including a possible restart. Additional memory is O(1+NetM). The disabled path returns immediately.

[cleanup/chain.rs](../../crates/rusty-air-sdr-dsp/src/cleanup/chain.rs) holds two channel states and four C = 1024 sample buffers. Construction takes O(C+N U+M+S+D+Q+InitT) work and the analogous space with InitM. Reset touches O(N+M+S+D) elements. Work in the register is the following upper bound for one active chunk, with Fr tracked spectral frames and Fa and Fn as above.

    Work = 1 + N + M + S + D + B S + B T
           + Fr N (log N + U) + Fa AT + Fn NT

This allows a reset on activation. Charge reset only when triggered for a tighter total. Count actual frame boundaries including carried partial windows. Both stereo paths are sequential and identical left and right inputs can share results. Bypassed master chunks can return after constant checks. Additional peak M is O(S+NetM) across chunks since the working arrays are retained.

## Parallel dispatch and scope

[workers.rs](../../crates/rusty-air-sdr-dsp/src/workers.rs) initializes the pool once with at most 16 threads. PoolT and PoolM include system discovery, worker startup and retained stack or pool resources, falling to constant access on later calls. ErrT and ErrM cover external error formatting and reporting. RayT and RayM cover scheduler work and storage. I items require I dispatches plus the sum of callback work CT. Add U times the largest callback scratch CM for U concurrent invocations and sum(COut) for allocations left in items. The serial fallback has U = 1. This is total work. Waiting and scheduling can affect elapsed time.

[lib.rs](../../crates/rusty-air-sdr-dsp/src/lib.rs) reexports modules. Five declarations in live.rs and util.rs have no body. The seven dedicated test files [channel/tests.rs](../../crates/rusty-air-sdr-dsp/src/channel/tests.rs), [cleanup/tests.rs](../../crates/rusty-air-sdr-dsp/src/cleanup/tests.rs), [cleanup/tests_more.rs](../../crates/rusty-air-sdr-dsp/src/cleanup/tests_more.rs), [faint/comb_tests.rs](../../crates/rusty-air-sdr-dsp/src/faint/comb_tests.rs), [faint/tests.rs](../../crates/rusty-air-sdr-dsp/src/faint/tests.rs) [spectrum/tests.rs](../../crates/rusty-air-sdr-dsp/src/spectrum/tests.rs) and [fir/tests.rs](../../crates/rusty-air-sdr-dsp/src/fir/tests.rs) and inline test modules are outside the production counts. External model internals, planner choices and arbitrary downstream trait implementations remain conditional.

## Performance trade-offs

| Potential change | Benefit | Cost or risk | What to measure first |
|---|---|---|---|
| Reuse plans and scratch across unchanged settings | Avoid setup and repeated allocations | Higher idle footprint if old capacities stay resident | Count size changes and sample retained capacities before adding caches. |
| Reduce transforms per frame | Lower X directly reduces spectrum work | Fewer averages can raise display noise. Short hops already have a one-transform minimum. | Record X, F, frame latency and noise variance at fixed rates. |
| Index accepted intervals in faint detection | Reduce the candidate overlap scan toward C log(1+H) | Additional index state and tie-order tests. Comb marking already uses an index. | Record C, H, A and time inside each pass on crowded captures. |
| Keep per-sample DSP together | Avoid serializing blocks and interrupting timing state | Shared compute can contend with rendering | Compare block deadlines, queue depth and dropped samples before any process split. |

These are static bounds and measurement priorities. They do not identify the cause of lag on a particular recording.
