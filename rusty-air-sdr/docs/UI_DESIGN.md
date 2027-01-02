# UI design of RustyAirSDR

Read this before you add, move, rename, change or test anything on the screen.

The doc says how the interface **should** work. Where the app does something else today, the difference is in
[Where the app differs today](#where-the-app-differs-today) with a number (G1, G2 ...). The rule wins over the
present code: do not copy a difference because it is already there. When you fix one, delete its row in the same
pull request.

Paths are relative to `rusty-air-sdr/crates/rusty-air-sdr-app/src/`.

## The check for one tab, button or input

Use this list twice: before you build a control, and when you test it. If one answer is missing, the control is
not ready.

1. **What does the user want to do when they look for this?** One sentence without the name of a feature or a
   protocol. No sentence: it does not belong on the screen.
2. **Is there already a way to do it?** Then extend that one. See [Where a thing goes](#where-a-thing-goes).
3. **Does its name say what is inside, or what happens?** Someone who sees only the label must guess right.
4. **What does the user see or hear when they use it?** Something changes at once, or a line says what was done.
5. **What does it show before there is data?** See [Empty states](#empty-states).
6. **When can it not work?** Stopped, a file instead of a radio, a mode without sound, a radio without the part.
   In each case it is greyed with a reason, or not there. See [Greyed or hidden](#greyed-or-hidden).
7. **Does it still do something when it is not on the screen?** Then that must be visible somewhere.
8. **Does it work with a finger at 390 x 800?** See [Phone](#phone).

## What the app is for

The app turns a radio, or a recording from one, into something a person can read, hear or see. Almost everything a
user does is a step of one path:

**get a signal** (source, gain) → **find it** (tune, spectrum, scan) → **know what it is** (identify, mode) →
**get its content** (sound, calls, decodes, text, pictures) → **keep it** (record, memory, history, export)

A person who starts the app for the first time must get to sound or decodes by following that path from the start
screen, without opening a menu.

| Who | What they come for | What the interface owes them |
|---|---|---|
| Curious listener | Plug in a cheap dongle and hear or see something | Good defaults, plain words, the next step always on screen |
| Monitoring hobbyist | Follow a trunked network, aircraft, pagers for hours | A dense and steady view: what is on now, what was missed |
| Radio amateur | Operate, log, spots, passes | The Ham and TX pages, and a clear line between receive and transmit |
| Signal hunter | Unknown signals, sweeps, measurements | Identify, Scan, numbers with units, export |

When their needs conflict, the RX page serves the first two. The others have pages and windows of their own.

## Principles

1. **One place, one name.** A feature has one home. Other places may link to it, but they do not hold a second copy.
2. **The screen tells the truth.** Nothing says "locked", "on" or "(12)" unless it is so for what the user is
   looking at now.
3. **Nothing is silent.** Every click has a visible result, and every empty area says why it is empty.
4. **Only what fits the mode.** The user picked a mode, so what the mode can never do is not on the screen.
5. **The user's choice stays.** The app does not switch the RF amplifier, move a tab, retune or change a setting by
   itself, unless a switch that is visibly on asks for it (Follow calls, a sweep).
6. **Receive is safe, transmit is deliberate.** Nothing on a receive screen can transmit or put power on the
   antenna without its own named switch.

## Where a thing goes

### The parts of the screen

| Part | Question it answers | Belongs there | Does not belong there |
|---|---|---|---|
| Page tabs (RX, TX, Ham, Scan) | What kind of work am I doing? | Work that needs the whole window | A feature with one list or a few settings |
| Top bar | What am I tuned to, is it working, how loud? | Start/Stop, frequency, mode, state, REC, volume | Settings, anything for a single mode |
| Left panel | How does the signal get in? | Source, record, gain, tuner, mode list | What was received |
| Spectrum and waterfall | What is on the air around me? | The picture, and tools that act on a signal in it | Lists |
| Right panel | What does this mode give me? | Results of the current mode, its reception, its settings | Settings of the app or the radio |
| Status bar | Is the machine healthy? | Rate, CPU, level, margin, dropped data, errors, clock | Anything to click, a reading that never has a value |
| Windows (from the menus) | I need this tool beside my work | Tools used now and then, with any mode | Anything needed on the main path |
| Settings window | How do I want the app to be? | Choices that are set once and stay | Actions, and controls used while listening |

### Deciding

Take the first line that fits:

1. It is an option of **one mode**: a setting of that mode (`Param`). It then appears in the Settings tab of the
   right panel by itself. Do not draw it by hand.
2. It is a **result of one mode**: the tab of the right panel for that kind of result. A view of its own (such as
   Aircraft) is right only when a map, a picture or grouping by thing answers what a list of messages cannot.
3. It acts on a **signal the user points at**: the right-click menu of the spectrum, and a button above the
   spectrum if it is used often.
4. It is about **the radio hardware**: the left panel, under Source or Gain.
5. It is a **display choice**: Settings > Spectrum and waterfall. It also goes in the Spectrum pop-up only if the
   user changes it while looking at a signal.
6. It **steps the radio** over frequencies: the Scan page.
7. It is a **tool for any mode**: a panel (`panels/`) in the menu whose question it answers.
8. None fits: ask in the pull request. Do not make a new page, menu or top-bar button for it.

A new page tab, a new menu, or a new button in the top bar needs the maintainer's agreement first.

### Menus

| Menu | Holds |
|---|---|
| Radio | The radio, sound, recording, and identifying signals |
| Scan | The parts of the Scan page |
| Data | What the app keeps: history, memories, frequencies, images, backups |
| Map | Position, passes, propagation |
| Tools | Measuring, analysing and building |
| Ham | The parts of the Ham page |
| Network | Connections to other programs and computers |

A window's title, its menu entry and its page tab use the same words. A tab may leave out a word that its page
already says ("Hunt lists" is "Lists" on the Scan page). It may not use another word.

## Tabs

### Rules

- **T1. The label is a noun for what is inside.** If the content changes, the label changes in the same pull
  request.
- **T2. A tab is there when this mode can fill it.** That is a fact about the mode, known before any signal comes.
  A mode that never makes pictures has no Images tab. If a mode makes something it did not declare, the tab appears
  and stays for that mode until the app closes, and the missing declaration is a bug.
- **T3. A tab holds data of the current mode only.** After a mode change nothing from the previous mode is left in
  it. Old results are in Data > History. A tab with a deliberate "All modes" switch may show more while it is on.
- **T4. The number in the label is the number of rows the user finds on opening it.** No number means none. Do not
  count settings: a number means "something arrived".
- **T5. The app does not change the tab by itself**, except when the mode changes. Then it opens the main tab of
  the new mode.
- **T6. The order never changes**; tabs that the mode does not have are left out.
- **T7. An empty tab explains itself** ([Empty states](#empty-states)).
- **T8. One tab is no tab.** Do not draw a row of tabs for a single page.
- **T9. At most two rows of tabs at 390 points wide.** If there are more, the group needs splitting or merging.

### The right panel

In this order. "Main tab" is the one that opens when the user picks the mode.

| Tab | Holds | There for | Main tab of |
|---|---|---|---|
| Aircraft | Aircraft in a table and on a map | Aviation modes | Aviation modes |
| Band scan | The channels of the band and the stations found | DAB, DVB-T/T2 | - |
| Calls | One row for each voice call with its participants, length, state and sound. Whole span shows the frequency in the details. TETRA also offers a timeline with a waveform when replay is available. | Digital voice and trunked modes | Those modes |
| Decodes | One row for each message of this mode | Modes that make messages | All modes not named elsewhere |
| Text | Running text, one page for each channel | CW, RTTY, teletext and other text modes | Those modes |
| Images | Pictures, also while they come in | TV, weather satellites, SSTV, fax | Those modes |
| Tables | Lists that the mode keeps up to date: cells, services, stations | Modes that make one | Modes that make only lists |
| Reception | Why it decodes well or badly: margin, carriers, errors | Every mode | Modes that give nothing else |
| Settings | The options of this mode | Modes that have options | Analogue voice and broadcast without messages |

- If a mode makes one table, the tab has the name of that table ("Cells", "Services") instead of "Tables".
- "Reception" is the tab that was called "Receiver". "Receiver" is also the word for RX 1 to RX 4 and for the
  whole app, and the tab answers "how good is the reception?".
- Above the tabs: the mode name and one line on what the mode is. "Reset this mode" is in the Settings tab, because
  it resets those settings.
- "Save" for a kind of result is inside the tab of that result, not in a menu above all tabs.

What a mode gives is written down in one place in the modes crate, not in a list of mode names in a UI file:
`rusty-air-sdr-modes/data/mode_outputs.tsv`, measured with the test signal of each mode. A new mode adds its line
there. `app/right_tabs.rs` reads it, and `main_tab` there picks the tab that opens.

### The Scan page

Each tab must answer a question that the others do not.

| Tab | Question | Empty until |
|---|---|---|
| Sweep range | Which channels are in use between A and B? | A sweep has run |
| Panorama | What does a range wider than my radio look like? | It is started |
| Hunt | Stop on the next active channel of my list | A hunt has run |
| Channels | Hear several channels of the captured band at once | A channel is added |
| Radios | Which radio does the scanning? | A radio is found |
| Lists | Which channels does Hunt step through? | A list has channels |
| Log | What was found, and when? | The first hit |
| Automate | Do something by itself when X is heard or at time T | A rule or job is added |
| Trunking | Follow the calls that a control channel announces | A control channel is received |

"Automate" was called "Learn", but it holds watchlists, rules, triggers and the scheduler: nothing in it
learns, and nothing in it teaches.

### The Ham page

Every tab works on the user's own station, log or contacts. "Heard" (once called "Spots") lists the stations that
the user's own decoders heard. "Cluster" lists the spots that other people sent. In amateur radio "spots" means the
second one, so the word must not name the first.

## Controls

### Which control for what

| The user | Control | Label |
|---|---|---|
| does something once | Button | A verb: "Export", "Clear", "Find devices" |
| opens a window or a dialog | Button that ends in "…" | Verb or noun: "Export…", "Library…" |
| starts something that runs until stopped | One button that changes its label | "Record audio" / "Stop audio" |
| turns a behaviour on or off | Check box; above the spectrum, a lit button | A noun or the positive statement: "Peak hold". The label does not change with the state |
| picks one of up to 4 short values | Buttons side by side, one lit | The values |
| picks one of more values | List | The name of the setting beside it |
| sets an amount and watches the result | Slider with its value and unit | The name of the setting beside it |
| sets an exact number | Number field with its unit | The name of the setting beside it |
| goes to a web page | Link | Where it goes |

### Rules

- **C1. A click has a result the user can see or hear.** If the result is not on the screen, a note says it
  (`notice::show`: "Saved 42 decodes to …"). Copying already shows a note by itself.
- **C2. No negative switches.** "Mute" is on when there is no sound. Do not add "Hear this channel" beside it.
- **C3. One setting, one function that draws it, one name.** The Settings window, a pop-up and a panel call the same
  function. The pattern is `widgets/display_settings.rs` with its `Place`.
- **C4. An option of an action stands with the action.** What an export contains is asked in the export, not by a
  tick box that looks like a view option.
- **C5. A setting works at once.** No Apply button, except where a change stops the reception (another source).
  The width of the receiver's filter works while its control is held: the marker on the spectrum, the number and the
  sound follow (`channel_width::is_live`). Another setting is sent when its control is let go, because it can start
  the receiver again.
- **C6. Something that cannot be undone asks first** and names what goes: "Delete 3 recordings?" with "Delete" and
  "Cancel", not "Are you sure?" with "Yes" and "No". Something that can be undone does not ask.
- **C7. A label that looks like a button is one.** Plain text does not take clicks. If text can be clicked (the
  tuning step today), draw it as a button.
- **C8. Hover text adds a reason or a limit.** It never holds something the user must know, because a finger cannot
  hover. It does not repeat the label.
- **C9. Every number has a unit**, and a time says its zone.
- **C10. Every control has a name for screen readers and tests**, also when it is drawn without text
  (`named_checkbox`, `widget_info`).
- **C11. What the picture shows can be moved in the picture.** The edges of the channel on the spectrum and the waterfall are
  controls of the filter width (`app/plot_mouse/edges.rs`), for the modes in the table of `channel_edges.rs`: those
  that take a new width without a click. They go the way of the slider, so the slider, the number, the marker and
  the sound agree. The width is written beside the held edge. The channel and the view do not move, a click still tunes,
  and the middle of a narrow filter stays free for the channel. The line of the channel is always for tuning: within 5
  points of it the mouse has the channel, also when an edge is there (the low cut of a sideband; zoom in, or use its
  handle or its slider). The cursor and the mark show what a press takes. A handle that is drawn works for the mouse too.
  A width that cannot be dragged shows no sign of it.

### Greyed or hidden

| Case | Do |
|---|---|
| It works, but not right now (stopped, empty list, a file is open) | Grey it. The reason is in the disabled hover text, and on the phone in a line of text. Use `act_button` |
| The open radio does not have it | Grey it and name what has it |
| This mode can never use it | Hide it |
| It is not built yet | Do not show it. No "coming soon", no reading that is always "--" |

**A hidden switch does nothing.** If a switch goes off the screen when the mode changes, its effect stops too. If it
must go on, the thing it controls is shown somewhere with a way to stop it (as "Monitoring all: stop" does).

### Actions with a higher bar

- **RF amplifier:** only the user's own click turns it on. It is off at every start. No preset, memory, automatic
  gain or scan touches it. The same holds for every radio.
- **Bias-tee:** only the user's own click, and the text says that it puts power on the cable.
- **Transmit:** only from the TX and Ham pages, armed by its own switch, with the state shown while it is armed.

## States and messages

### The state of reception

One function decides the state, and every place shows the same word for it:

| Word | When | Colour |
|---|---|---|
| Stopped | The receiver does not run | weak text |
| Starting | The source is being opened; a radio can take seconds. The button is Stop | weak text |
| Searching | It runs, and this channel has no signal of this mode | weak text |
| Receiving | It runs, and this channel is locked, or the mode has no lock and there is a signal | good |
| End of file | The recording was played to its end | weak text |
| Error | The source, the radio, the engine or the plugin of the mode failed | error, with the reason and "Retry" |

If only another channel of the span is locked, the word is "Searching", and "another channel is active" is said
beside it. The detail (frame sync, "mono") is in the Reception tab.

### After the end of a run

After Stop, the end of a file or a failure, nothing on the screen may look live.

- **What people still look at stays, and says that it is old:** the spectrum curve ("The last picture before Stop"), the
  waterfall and the tables ("What is below is from before."). The same for a video frame and for the planes on the map, which do not fly
  on. Decodes, calls, text and finished images are lists of what came.
- **What is only true now goes:** signal level, SNR, lock and the state text of the receiver.
- **The next start clears the curve, the tables and the state.** The curve
  also goes when its frequencies are no longer right: another centre or source, or another rate while it runs.

### Empty states

An empty area has up to three short sentences. The first two are always there.

1. **What comes here**, for this mode. Not a list of other modes.
2. **Why there is nothing now**, from the real state.
3. **What to do**, if the user can do something. If it is one action, put its button there.

| State | Example for the Calls tab in DMR |
|---|---|
| Stopped | "Each DMR call appears here with its talkgroup and radio ID. The receiver is stopped." [Start] |
| Searching | "Each DMR call ... No DMR signal on 446.0063 MHz. Tune to an active channel, or press Identify to see what is there." |
| Receiving, nothing yet | "Each DMR call ... DMR signal found, no call yet." |
| All filtered out | "No call matches the search. 14 are hidden." [Clear search] |

"No decodes yet." is not enough: it does not say whether to wait, to tune or to start.

### Errors and notes

- An error says what failed, why, and what to do next, in that order. It stays until it is solved or closed.
- It is shown beside the control that caused it. An error of the source or the engine is in the status bar, and on
  the phone under the top bar.
- A failed save of the app's own files (settings, memories, presets) has no control beside it. It is in a line at the top
  of the window, on the phone too, with "Try again" and "Close" (`save_note.rs`). Save such files with
  `rusty_air_sdr_store::saves::later`, which reports there.
- Do not show the text of a library error alone. Put it after the sentence for the user.
- A success is a note for a few seconds (`notice::show`), never a window to close.

## Names

One word has one meaning. Use these words in labels, hover text, help and documents.

| Use | For | Not |
|---|---|---|
| Mode | What the receiver decodes (FM, DMR, ADS-B) | Protocol, decoder |
| Source | The radio, file or server the samples come from | Input |
| Radio | The hardware | Device (except a sound device), SDR |
| Channel | The part of the spectrum the receiver listens to | - |
| Centre | The frequency in the middle of the capture | LO |
| Decode | One message from a receiver | Packet, frame (in general labels) |
| Call | One voice transmission with its talkgroup | - |
| Memory | A frequency the user kept | Bookmark, favourite, star |
| Favourite | A mode or a server that the user keeps at the top of its list. A mode has a star before it (`widgets/fav_modes.rs`) | Bookmark. "Star" is only the button |
| Recording | A file of sound or IQ | Capture (in general labels) |
| Page | RX, TX, Ham, Scan | Workspace, tab |
| Profile | All settings saved under a name | Workspace |
| Preset | Radio settings saved under a name | - |
| Window layout | A saved docking arrangement | - |
| Mute | No sound | Hear this channel |
| Report a problem | The link to the issue page | Report a bug |
| Scan | The Scan page and its menu | Any single action |
| Sweep range / Panorama / Hunt / Band scan | The four ways to step the radio, as described above | Scan, fast scan, scanner |
| Identify / Identify all / Pick | Name the tuned signal / every signal in the capture once / the one clicked | Scan |

"Settings" alone means the settings of the app. The others are named in full: "Radio settings", and in the right
panel the tab is "Settings" because the mode name stands above it.

Text style: sentence case ("Peak hold", not "Peak Hold"). British spelling ("centre", "colour"). Short, simple
sentences, because many users read English as a second language. No exclamation marks. "MHz", "kHz", "dB" with a
space before the unit. Settings paths are written "Settings > Radio".

## Look

The app uses egui with its dark and light themes. A new part must be right in dark, light and high contrast.

### Colour

Colour has a meaning, and it is never the only sign of it: a word or a shape says the same.

| Meaning | Dark | Light | Used for |
|---|---|---|---|
| Good | 110, 200, 120 | 30, 120, 55 | Receiving, active, enough margin |
| Attention | 230, 170, 60 | 140, 85, 0 | A sweep holds the radio, encrypted, codec missing, weak |
| Error | 255, 110, 100 | 190, 40, 35 | Failed, clipping |
| Recording | white on 200, 55, 50 | white on 200, 55, 50 | REC, Stop |
| Selected | theme accent | theme accent | The lit tab, switch or row |
| Not important | weak text | weak text | Units, hints, stopped |

The light values are different because the dark ones cannot be read on white: green 110, 200, 120 has a contrast
of about 1.9 to 1 there, and text needs 4.5 to 1. Take these colours from one place in the code
(`rusty-air-sdr-app/src/colors.rs`), by meaning. Do not
write `Color32::from_rgb` for a state in a panel. Colours of data (waterfall, traces, map tracks, mode colours) are
a separate set and may differ.

### Size and spacing

- Use the text styles of egui: heading for the title of a page, strong for the title of a section, body for the
  rest, monospace for frequencies, times and IDs. `.small()` is only for a caption that nobody has to read.
- Use the spacing of the theme. In a form, the name is on the left and the control on the right, in a grid.
- Sections of a panel have a heading. Use a rule between groups, not a frame in a frame.
- The main action of a page is first, at the top left. A page has one main action.
- Advanced options are closed under "Advanced". What is inside must not be needed for a first result.
- Numbers that change many times per second have a fixed width, so that nothing beside them moves.

### Desktop sizes

Check 1400 x 860 (the first start) and 1024 x 700. Nothing may be cut off or drawn over something else. A row that
does not fit wraps; it does not run out of the window. Both side panels are open at the first start, so the spectrum
is narrow by default.

## Phone

The phone layout is used on Android, in a window under 600 x 480 points, and with View > Phone layout
(`app/mobile.rs`, `widgets/phone_bar.rs`). It shows **the same parts in another arrangement**. A feature is not
finished while it is missing there.

| Phone tab | Holds | On the desktop |
|---|---|---|
| Spectrum | The spectrum, the waterfall and their tools; the channel width of the mode under them, to see the marker while it moves (`app/mobile/width.rs`) | Centre, Settings tab of the right panel |
| Radio | Source, record, gain, tuner | Left panel |
| Modes | The mode list, the favourites first | Mode section of the left panel |
| Results | The tabs of the right panel | Right panel |
| More | TX, Ham, Scan, windows, settings | Page tabs and menus |

"Results" was called "Decodes". It also holds calls, text, pictures and settings, and "Decodes" is the name of
one tab inside it.

- **P1.** A control is at least 44 points high, with space around it (`touch_sized`, `TOUCH_H`).
- **P2.** Nothing is available only by hover, right click, wheel or keyboard. A long press may be a shortcut, not the
  only way.
- **P3.** One column. A name stands above its control. Nothing scrolls sideways except a wide table.
- **P4.** A window is a sheet over the page with a visible Close (`widgets/sheet.rs`).
- **P5.** A table that needs more than three columns shows each row as two lines: the main thing, then the details.
- **P6.** The reason why something is greyed is visible as text.
- **P7.** A picked item leads to its result: after picking a mode or a file, the Spectrum tab opens.
- **P8.** A finger on the spectrum or the waterfall moves the view, and at the edge of the band the radio. Only a
  drag that starts within 22 points of the channel line, where the handle on the waterfall is, moves the channel
  (`app/plot_touch/marker.rs`). The start of the touch decides it, until the finger is up; a second finger makes
  it a pinch. The held channel stays under the finger: in a view so narrow that the tuning step is wider than 20
  points it moves in a tenth or a hundredth of the step. On a low waterfall (a phone on its side) the handle is
  smaller. The edges of the filter have handles on the spectrum, beside the channel and not over the 22 points of
  its line (`app/plot_mouse/edges/place.rs`), also when the filter is narrow. There are none when the setting cannot
  bring an edge 16 points from the line at this zoom, or when the spectrum is under 60 points high: neither depends on
  the width of now, so a drag does not take its own handle away. The note with the width is beside the held handle,
  and the width row shows the cut that is dragged. Anything else on the plot that a finger can drag needs a handle that shows, too. The mouse drags with
  the right or the middle button in the same way, and the frequency scale moves the radio at once.
- **P9.** A picture that is dragged moves in the frame of the pointer and does not wait for the radio: what is
  not received yet is blank, what was received stays at its frequencies, and a level or a scale does not jump for
  it.
- **P10.** A drag that moves the radio does not change what is listened to: the channel stays on its frequency
  (its marker moves with the picture). At the edge of the band the marker rests and the channel moves along, with
  its whole width in the band; a line on the waterfall says so until a second after the finger or the button is up.
  When the same drag comes back to the frequency that the channel had at its start, the channel is there again. The
  rule is in `app/central/kept.rs`.

A feature that makes no sense on a phone (docking) is left out on purpose, and the pull request says so.

## Testing the interface

Whoever tests uses the app as a user would and does not only read the change.

1. **Start with a task, not with the control.** For example "hear a DMR call and save it". Note each place where you
   had to stop and think.
2. **Go through the check at the top** for each tab, button and input that changed, and for what stands beside it.
3. **Feed it.** A tab passes only when it was seen filled with the right content from a real recording or the
   simulated radio, and also seen empty. "It did not crash" is not a pass.
4. **Change the state while it is open:** stop, change the mode, open a file, unplug the source, fill the list and
   clear it. Look for something left over from before.
5. **Look at it** at 1400 x 860, 1024 x 700 and 390 x 800, in the dark and the light theme.
6. **Report** each finding with a picture, what you expected, the rule (for example T3 or C1), and how bad it is:
   *wrong* (it says or does something false), *stuck* (the user cannot go on), *unclear*, or *untidy*.

Pictures without a radio:

```sh
rustyairsdr --start --size 390x800 --screenshot out.png --screenshot-frames 300 \
  --device "bandsim:signals=97.4:-35:150/98.0:-30:150,noise=-85,center=98" --tab phone/spectrum
```

`--show settings:<mode>`, `calls:<mode>`, `receiver:<mode>`, `aircraft:<mode>` or `bandscan:<mode>` opens a tab of the
right panel, `--show panel:<id>` a window, and `--tab scan/hunt` or `--tab ham/log` a page. Tests of the interface are
in `app/*_tests.rs`; `app/audit_tests/` clicks every control and reports the ones that change nothing.

For a pull request that changes the screen, write: the task it serves, which rules it touches, pictures at desktop
and phone size, and the rows it removes from the table below.

## Where the app differs today

State of `main` at `9386e2e0`. "Code" means it was found by reading the code; "seen" means it was seen in
the running app (Windows, simulated radio, 1400 x 860, 1024 x 700 and 390 x 800).

| # | Today | Rule | Found |
|---|---|---|---|
| G15 | "Hear this channel" is Mute the other way round (`app/side.rs`) | C2 | Code |
| G16 | The tuning step in the top bar looks like a caption and is a button (`widgets/toolbar.rs`) | C7 | Code |
| G18 | Settings > Units > "Clock and time stamps" changes only the clock of the status bar. The lists of decodes and calls stay in UTC | C1 | Code |
| G19 | Settings > Recording has one row that only says to go to another window | C1 | Code |
| G20 | "FFT size" is in Settings twice (Spectrum, Performance). "Click on the spectrum" is under Radio, and the wheel is under Spectrum | Principle 1 | Code |
| G21 | Two calibrations: "Calibrate..." in Radio settings, and Tools > Frequency calibration | Principle 1 | Code |
| G22 | Two recorders of calls: "Record each call", and "Record the calls (WAV)" in the Voice monitor | Principle 1 | Code |
| G23 | The star says "Bookmark", the button beside it "Memory". "Report a bug" and "Report a problem" are the same link. | Names | Code |
| G24 | State colours are written by hand in the panels, in several greens, ambers and reds. The usual green and amber cannot be read on the light theme (contrast 1.9 to 1) | Colour | Code |
| G25 | The buttons above the spectrum, and those of the receivers on a phone on its side, are 34 points high (`PHONE_HEADER_H`, `LOW_H`), and the More tab has the desktop menu bar in a row that scrolls sideways | P1, P3 | Code |
| G26 | Reasons for greyed controls are hover text on the phone too | P6 | Code |
| G30 | The carriers in the Reception tab have headers and no text when empty | T7 | Seen |
| G36 | Scan > Automate: the automation rules are edited as raw JSON | What the app is for (plain words) | Seen |
| G38 | A mode that makes one table still calls the tab "Tables", not by the name of the table | The right panel | Code |
| G41 | The Trunking panel shows "Grants 0" and two empty tables while grants are decoded, and does not say that Follow calls is off | T1 | Reported from pictures |
| G37 | Scan > Hunt has Hold, Skip and Lock out twice, and its own log beside the Log tab | Principle 1 | Seen |

## Defaults that may change

These two rules are product choices. They are the working default: build to them. The maintainer has not confirmed
them and can still change either one.

| Choice | Default | The other way |
|---|---|---|
| Which tab opens when a mode is picked (T5, T6) | The main tab of the mode, with Settings last in the row | The tab that was open, with Settings first |
| What Decodes and Calls list (T3, T4) | The current mode, with a switch "All modes"; Data > History keeps everything | Everything since the app started |
