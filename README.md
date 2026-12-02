# Game Physics Learning

A repo for me learning game physics, following [Game Physics in One Weekend](https://gamephysicsweekend.github.io/).

Run the scene with `cargo run`. The camera uses `assets/tree_lined_driveway_4k.hdr`
as its skybox and environment lighting. The panorama is converted once after loading
to a 512-pixel-per-face HDR cubemap. Diffuse lighting and roughness-dependent reflection
maps are integrated once on the CPU, including every HDR pixel so the tiny bright sun
does not produce noisy lighting samples. This adds some work when loading the scene,
but needs no ongoing filtering pass.
Bright HDR values are scaled into the cubemap's floating-point range, with matching
brightness compensation to preserve the original lighting.
Adjust `ENVIRONMENT_BRIGHTNESS` or `FACE_SIZE` in `src/skybox.rs` to tune brightness or resolution.
