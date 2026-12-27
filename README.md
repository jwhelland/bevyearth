# Bevy Earth

<img src="./assets/bevyearth.png" width="100%"/>

## What is Bevy Earth?

Bevy Earth is an interactive 3D application that lets you explore Earth from space while tracking real satellites as they orbit our planet. Using general perturbations (GP) orbital data from the [CelesTrak](https://celestrak.org) satellite database, you can watch thousands of satellites move in their actual orbits around a beautifully rendered Earth model. Try loading all the Starlink satellites in the Group list for some real fun!

## Why
This is a toy project to help me learn Bevy and Rust, along with a good dose of AI pair programming (thank you Anthropic, Google, xAi and OpenAI).

**What a world we live in!**

## Features

- **Real-time Satellite Tracking**: Watch satellites move in their actual orbits using GP orbital elements (including six-digit NORAD IDs)
- **Orbital Data Caching**: Intelligent caching system stores satellite data locally for faster loading and offline access
- **Camera Tracking**: Follow any satellite with smooth camera movement as it orbits Earth
- **Interactive 3D Earth**: Navigate around a detailed Earth model with realistic textures
- **Moon View**: See the Moon with realistic orbital mechanics and the ability to focus the camera on it
- **Launch Tracking**: View upcoming rocket launches with 3D launch pad markers on Earth
- **Space Events**: Stay informed about upcoming space events and missions
- **Satellite Groups**: Browse and select different types of satellites (weather, communication, scientific, etc.)
- **City Visualization**: See major cities marked on the Earth's surface
- **Ground Tracks & Trails**: Visualize satellite ground tracks and orbit trails
- **Time Controls**: Speed up or slow down time to see orbital patterns
- **Satellite Management**: Add, remove, and organize satellites in your view
- **Polished UI**: Resizable panels, top bar quick actions, and a cohesive theme

## Getting Started

1. Install Rust from [rustup.rs](https://rustup.rs/). This project uses Rust **1.97.1** (pinned in `rust-toolchain.toml`) and Bevy **0.20**.
2. Clone this repository
3. Run `cargo run` to start the application
4. Use the mouse to navigate around Earth and the UI panel to manage satellites

## Docs

- [Coordinate frames](docs/coordinates.md)
- [Bevy 0.20 migration and validation](docs/bevy-0.20-upgrade.md)

## Controls

- **Mouse**: Left drag orbits the active Earth/Moon center; the wheel or trackpad scroll zooms. Panning is disabled to keep the body centered. Camera input pauses over UI panels and during automatic tracking.
- **Top Bar**: Time controls, quick panel toggles, and camera shortcuts
- **Left/Right Panels**: Manage satellite groups, individual satellites, and visualization options
- **Satellite Tracking**: Click any satellite's NORAD ID to start camera tracking
- **Keyboard Shortcuts**:
  - `H`: Toggle left panel (visualization)
  - `J`: Toggle right panel (satellite controls)
  - `L`: Toggle bottom panel (status)
  - `V`: Toggle 3D viewport cropping

## Large constellations

The satellite list creates controls only for the visible rows and a few nearby rows. Scroll through the full group or close the panel without interrupting tracking, trails, or orbital updates. Hover over a row or focus one of its controls to see the full satellite name below the list.

When the status bar shows **Trails simplified**, the app is sharing a budget of 512,000 history points and 160,000 line segments across enabled trails. The tracked satellite gets first priority for full detail. Nearby satellites get more drawing detail than distant ones.

The visibility heatmap updates once a complete snapshot is ready. **Base chunk size** controls how many vertices each background task handles for large groups. Small groups process more vertices per task. **Chunks/frame** limits how many tasks can start in one frame.

## Satellite Camera Tracking

The camera tracking feature allows you to follow satellites as they move through their orbits:

1. **Start Tracking**: Click on any satellite's NORAD ID in the satellite list
2. **Visual Indicators**: The tracked satellite has a highlighted button with `>` before its NORAD ID
3. **Stop Tracking**: Use the "Stop Tracking" button in the Camera Tracking section or click the NORAD ID again
4. **Configure**: Adjust tracking distance (1-20km) and smoothness in the UI
5. **Switch Targets**: Click another satellite to switch tracking

## Moon View

Bevy Earth includes a realistic 3D moon model:

- **Orbital Mechanics**: The Moon follows realistic orbital calculations around Earth
- **Camera Focus**: Switch camera focus between Earth and Moon using the UI controls
- **Accurate Positioning**: Moon position updates in real-time based on the simulation time

## Launch and Event Tracking

Stay informed about upcoming space activities:

- **Upcoming Launches**: View the next rocket launches with details including launch provider, mission name, and target orbit
- **Launch Pad Markers**: See 3D rocket markers at launch pad locations on Earth with animated pulse effects
- **Space Events**: Browse upcoming space events such as spacecraft arrivals, EVAs, and other significant milestones
- **Launch Library API**: Data is fetched from [The Space Devs Launch Library](https://thespacedevs.com/) and refreshed automatically
- **Interactive Markers**: Click on launch pad markers to view detailed launch information

## Orbital Data Caching

Bevy Earth requests gzip-compressed GP CSV from CelesTrak for individual satellites and satellite groups. Unlike the legacy two-line element (TLE) format, GP CSV can represent catalog IDs of up to nine digits. The orbital elements are passed directly to SGP4 using the same coordinate conventions as before.

- **Single satellites:** Reuse cached elements while their epoch is less than seven days old (configurable), or the query was fetched less than two hours ago.
- **Groups:** Reuse the full last successful group snapshot for at least two hours, including across app restarts. Successful group downloads also populate the individual-satellite cache. The terminal reports `[GP NETWORK]`, `[GP CACHE HIT]`, or `[GP CACHE FALLBACK]` for every group load.
- **Offline access:** Expired snapshots remain available if a query fails. The UI reports when cached data is being used as a fallback. Empty or malformed responses do not replace a good snapshot.
- **Download policy:** A given query is attempted at most once per two hours. If CelesTrak returns a non-200 HTTP response, the worker stops further CelesTrak downloads for that app session and reports the error. Investigate before restarting. See [CelesTrak's usage policy](https://celestrak.org/usage-policy.php).
- **Legacy compatibility:** Existing individual TLE cache files remain readable and are not modified. New GP snapshots and attempt timestamps live in the `gp/` subdirectory. With disk caching disabled or unavailable, the same safeguards apply in memory for the current session.

**Cache location:**
- macOS: `~/Library/Caches/bevyearth/tle/gp/`
- Linux: `~/.cache/bevyearth/tle/gp/`
- Windows: `%LOCALAPPDATA%\bevyearth\tle\gp\`

## Inspiration 
- https://blog.graysonhead.net/posts/bevy-proc-earth-1
- https://github.com/jan-tennert/solarsim
- https://celestrak.org
