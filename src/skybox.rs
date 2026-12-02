use std::f32::consts::{PI, TAU};

use bevy::{
    asset::RenderAssetUsages,
    light::Skybox,
    prelude::*,
    render::render_resource::{
        Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
    },
};

const FACE_SIZE: u32 = 512;
const ENVIRONMENT_BRIGHTNESS: f32 = 1000.0;

pub struct SkyboxPlugin;

impl Plugin for SkyboxPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, prepare_skybox);
    }
}

// Keep the source alive until the asset server has finished loading it.
#[derive(Component)]
pub(crate) struct Panorama(pub Handle<Image>);

fn prepare_skybox(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    cameras: Query<(Entity, &Panorama)>,
) {
    for (entity, panorama) in &cameras {
        let Some(source) = images.get(&panorama.0) else {
            continue;
        };
        let (cubemap_image, brightness_scale) = panorama_to_cubemap(source, FACE_SIZE);
        let samples = lighting_samples(source, brightness_scale);
        let diffuse_image = diffuse_cubemap(&samples);
        let specular_image = specular_cubemap(&cubemap_image, &samples);
        let diffuse_map = images.add(diffuse_image);
        let specular_map = images.add(specular_image);
        let cubemap = images.add(cubemap_image);
        commands
            .entity(entity)
            .insert((
                Skybox {
                    image: Some(cubemap.clone()),
                    brightness: ENVIRONMENT_BRIGHTNESS * brightness_scale,
                    ..default()
                },
                EnvironmentMapLight {
                    diffuse_map,
                    specular_map,
                    intensity: ENVIRONMENT_BRIGHTNESS * brightness_scale,
                    ..default()
                },
            ))
            .remove::<Panorama>();
    }
}

fn cube_direction(face: u32, u: f32, v: f32) -> Vec3 {
    match face {
        0 => Vec3::new(1.0, -v, -u),
        1 => Vec3::new(-1.0, -v, u),
        2 => Vec3::new(u, 1.0, v),
        3 => Vec3::new(u, -1.0, -v),
        4 => Vec3::new(u, -v, 1.0),
        _ => Vec3::new(-u, -v, -1.0),
    }
    .normalize()
}

#[derive(Clone, Copy, Default)]
struct LightingSample {
    direction: Vec3,
    radiance: Vec3,
    solid_angle: f32,
}

fn lighting_samples(source: &Image, brightness_scale: f32) -> Vec<LightingSample> {
    // Integrate every HDR pixel into angular bins. Unlike random hemisphere
    // sampling, this always includes the tiny sun and preserves its energy.
    let width = source.width() as usize;
    let height = source.height() as usize;
    let bins_x = width.min(64);
    let bins_y = height.min(32);
    let mut samples = vec![LightingSample::default(); bins_x * bins_y];
    let bytes = source.data.as_ref().unwrap();
    for y in 0..height {
        let row_weight = ((PI * y as f32 / height as f32).cos()
            - (PI * (y + 1) as f32 / height as f32).cos())
            * TAU
            / width as f32;
        for x in 0..width {
            let offset = (y * width + x) * 16;
            let channel =
                |i| f32::from_le_bytes(bytes[offset + i..offset + i + 4].try_into().unwrap());
            let rgb = Vec3::new(channel(0), channel(4), channel(8));
            let sample = &mut samples[y * bins_y / height * bins_x + x * bins_x / width];
            sample.radiance += rgb * (row_weight / brightness_scale);
            sample.solid_angle += row_weight;
        }
    }
    for (index, sample) in samples.iter_mut().enumerate() {
        let latitude = PI * (0.5 - ((index / bins_x) as f32 + 0.5) / bins_y as f32);
        let longitude = TAU * (((index % bins_x) as f32 + 0.5) / bins_x as f32 - 0.5);
        sample.direction = Vec3::new(
            latitude.cos() * longitude.cos(),
            latitude.sin(),
            latitude.cos() * longitude.sin(),
        );
    }
    samples
}

fn diffuse_cubemap(samples: &[LightingSample]) -> Image {
    const SIZE: u32 = 16;
    let mut cube = Image::new_fill(
        Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        &[0; 8],
        TextureFormat::Rgba16Float,
        RenderAssetUsages::all(),
    );
    cube.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    for face in 0..6 {
        for y in 0..SIZE {
            for x in 0..SIZE {
                let normal = cube_direction(
                    face,
                    2.0 * (x as f32 + 0.5) / SIZE as f32 - 1.0,
                    2.0 * (y as f32 + 0.5) / SIZE as f32 - 1.0,
                );
                let rgb = samples.iter().fold(Vec3::ZERO, |sum, sample| {
                    sum + sample.radiance * (normal.dot(sample.direction).max(0.0) / PI)
                });
                cube.set_color_at_3d(x, y, face, Color::linear_rgb(rgb.x, rgb.y, rgb.z))
                    .unwrap();
            }
        }
    }
    cube
}

fn specular_cubemap(source: &Image, samples: &[LightingSample]) -> Image {
    let size = source.width().min(128);
    let mip_count = size.ilog2() + 1;
    let mut cube = Image::new_fill(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        &[0; 8],
        TextureFormat::Rgba16Float,
        RenderAssetUsages::all(),
    );
    cube.texture_descriptor.mip_level_count = mip_count;
    cube.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    let mut data = Vec::new();
    // Image's default LayerMajor layout stores every mip of one face together.
    for face in 0..6 {
        for mip in 0..mip_count {
            let mip_size = size >> mip;
            let roughness = mip as f32 / (mip_count - 1).max(1) as f32;
            let alpha_squared = roughness.powi(4);
            let mut image = Image::new_fill(
                Extent3d {
                    width: mip_size,
                    height: mip_size,
                    depth_or_array_layers: 1,
                },
                TextureDimension::D2,
                &[0; 8],
                TextureFormat::Rgba16Float,
                RenderAssetUsages::all(),
            );
            for y in 0..mip_size {
                for x in 0..mip_size {
                    let rgb = if mip < 2 {
                        // Area averaging retains the narrow sun at sharp roughness levels.
                        let step = source.width() / mip_size;
                        let mut sum = Vec3::ZERO;
                        for sy in y * step..(y + 1) * step {
                            for sx in x * step..(x + 1) * step {
                                let c = source.get_color_at_3d(sx, sy, face).unwrap().to_linear();
                                sum += Vec3::new(c.red, c.green, c.blue);
                            }
                        }
                        sum / (step * step) as f32
                    } else {
                        let normal = cube_direction(
                            face,
                            2.0 * (x as f32 + 0.5) / mip_size as f32 - 1.0,
                            2.0 * (y as f32 + 0.5) / mip_size as f32 - 1.0,
                        );
                        let mut sum = Vec3::ZERO;
                        let mut total_weight = 0.0;
                        for sample in samples {
                            let ndotl = normal.dot(sample.direction).max(0.0);
                            let ndoth_squared = (1.0 + ndotl) * 0.5;
                            let denominator = ndoth_squared * (alpha_squared - 1.0) + 1.0;
                            let visibility = 2.0 * ndotl
                                / (ndotl
                                    + (alpha_squared + (1.0 - alpha_squared) * ndotl * ndotl)
                                        .sqrt());
                            // GGX convolution for V=N, normalized to preserve constant radiance.
                            let weight = alpha_squared * ndotl * visibility / denominator.powi(2);
                            sum += sample.radiance * weight;
                            total_weight += sample.solid_angle * weight;
                        }
                        sum / total_weight.max(f32::MIN_POSITIVE)
                    };
                    image
                        .set_color_at(x, y, Color::linear_rgb(rgb.x, rgb.y, rgb.z))
                        .unwrap();
                }
            }
            data.extend(image.data.unwrap());
        }
    }
    cube.data = Some(data);
    cube
}

fn panorama_to_cubemap(source: &Image, size: u32) -> (Image, f32) {
    // The HDR loader produces f32 pixels, but the lighting cubemaps store f16.
    // Normalize before conversion so bright sun texels cannot become infinity.
    // Restore their original radiance through the skybox/light intensity instead.
    assert_eq!(source.texture_descriptor.format, TextureFormat::Rgba32Float);
    let peak = source
        .data
        .as_ref()
        .expect("HDR panorama must contain pixels")
        .chunks_exact(4)
        .map(|bytes| f32::from_le_bytes(bytes.try_into().unwrap()))
        .fold(0.0_f32, f32::max);
    let brightness_scale = (peak / 1024.0).max(1.0);
    let mut cube = Image::new_fill(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        &[0; 8],
        TextureFormat::Rgba16Float,
        RenderAssetUsages::all(),
    );
    cube.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });

    let width = source.width() as f32;
    let height = source.height() as f32;
    for face in 0..6 {
        for y in 0..size {
            for x in 0..size {
                let u = 2.0 * (x as f32 + 0.5) / size as f32 - 1.0;
                let v = 2.0 * (y as f32 + 0.5) / size as f32 - 1.0;
                // WebGPU cubemap layer order: +X, -X, +Y, -Y, +Z, -Z.
                let direction = cube_direction(face, u, v);
                let px = (0.5 + direction.z.atan2(direction.x) / TAU) * width - 0.5;
                let py = (0.5 - direction.y.asin() / PI) * height - 0.5;
                let sample = |sx: f32, sy: f32| {
                    source
                        .get_color_at(
                            sx.rem_euclid(width) as u32,
                            sy.clamp(0.0, height - 1.0) as u32,
                        )
                        .expect("HDR panorama must contain readable pixels")
                        .to_linear()
                };
                // Wrap longitude and clamp latitude when interpolating at the seams.
                let top = sample(px.floor(), py.floor())
                    .mix(&sample(px.floor() + 1.0, py.floor()), px - px.floor());
                let bottom = sample(px.floor(), py.floor() + 1.0)
                    .mix(&sample(px.floor() + 1.0, py.floor() + 1.0), px - px.floor());
                let color = top.mix(&bottom, py - py.floor());
                let color = Color::linear_rgb(
                    color.red / brightness_scale,
                    color.green / brightness_scale,
                    color.blue / brightness_scale,
                );
                cube.set_color_at_3d(x, y, face, color)
                    .expect("cubemap coordinates and format are valid");
            }
        }
    }
    (cube, brightness_scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn constant_panorama(rgb: [f32; 3]) -> Image {
        let pixel: Vec<_> = rgb
            .into_iter()
            .chain([1.0])
            .flat_map(f32::to_le_bytes)
            .collect();
        Image::new_fill(
            Extent3d {
                width: 64,
                height: 32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &pixel,
            TextureFormat::Rgba32Float,
            RenderAssetUsages::all(),
        )
    }

    #[test]
    fn diffuse_and_all_specular_mips_preserve_uniform_radiance() {
        let panorama = constant_panorama([2.0, 1.0, 0.5]);
        let samples = lighting_samples(&panorama, 1.0);
        assert!((samples.iter().map(|s| s.solid_angle).sum::<f32>() - 4.0 * PI).abs() < 0.001);
        let diffuse = diffuse_cubemap(&samples);
        for face in 0..6 {
            for y in 0..diffuse.height() {
                for x in 0..diffuse.width() {
                    let c = diffuse.get_color_at_3d(x, y, face).unwrap().to_linear();
                    assert!(
                        Vec3::new(c.red, c.green, c.blue)
                            .abs_diff_eq(Vec3::new(2.0, 1.0, 0.5), 0.005)
                    );
                }
            }
        }
        let (cube, _) = panorama_to_cubemap(&panorama, 8);
        let specular = specular_cubemap(&cube, &samples);
        let data = specular.data.as_ref().unwrap();
        let mut offset = 0;
        for _face in 0..6 {
            for mip in 0..specular.texture_descriptor.mip_level_count {
                let size = specular.width() >> mip;
                let len = (size * size * 8) as usize;
                let image = Image::new(
                    Extent3d {
                        width: size,
                        height: size,
                        depth_or_array_layers: 1,
                    },
                    TextureDimension::D2,
                    data[offset..offset + len].to_vec(),
                    TextureFormat::Rgba16Float,
                    RenderAssetUsages::all(),
                );
                for y in 0..size {
                    for x in 0..size {
                        let c = image.get_color_at(x, y).unwrap().to_linear();
                        assert!(
                            Vec3::new(c.red, c.green, c.blue)
                                .abs_diff_eq(Vec3::new(2.0, 1.0, 0.5), 0.005)
                        );
                    }
                }
                offset += len;
            }
        }
        assert_eq!(offset, data.len());
    }

    #[test]
    fn a_tiny_bright_sun_produces_smooth_diffuse_lighting() {
        let mut panorama = constant_panorama([0.0; 3]);
        panorama
            .set_color_at(32, 8, Color::linear_rgb(100_000.0, 100_000.0, 100_000.0))
            .unwrap();
        let samples = lighting_samples(&panorama, 100.0);
        let energy = samples.iter().map(|s| s.radiance.x).sum::<f32>() / PI;
        assert!(energy > 1.0, "the small bright sun must not be missed");
        let diffuse = diffuse_cubemap(&samples);
        let mut maximum = 0.0_f32;
        for face in 0..6 {
            for y in 0..diffuse.height() {
                for x in 0..diffuse.width() {
                    let value = diffuse.get_color_at_3d(x, y, face).unwrap().to_linear().red;
                    assert!(value.is_finite() && value >= 0.0);
                    maximum = maximum.max(value);
                    if x > 0 {
                        let previous = diffuse
                            .get_color_at_3d(x - 1, y, face)
                            .unwrap()
                            .to_linear()
                            .red;
                        assert!((value - previous).abs() < energy * 0.13);
                    }
                    if y > 0 {
                        let previous = diffuse
                            .get_color_at_3d(x, y - 1, face)
                            .unwrap()
                            .to_linear()
                            .red;
                        assert!((value - previous).abs() < energy * 0.13);
                    }
                }
            }
        }
        assert!(maximum > energy * 0.98);
    }

    #[test]
    fn cubemap_preserves_hdr_values_and_orients_all_six_faces() {
        let mut panorama = Image::new_fill(
            Extent3d {
                width: 512,
                height: 256,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &[0; 16],
            TextureFormat::Rgba32Float,
            RenderAssetUsages::all(),
        );
        // Encode the world direction in RGB, with values above 1 to exercise HDR.
        for y in 0..256 {
            let latitude = PI * (0.5 - (y as f32 + 0.5) / 256.0);
            for x in 0..512 {
                let longitude = TAU * ((x as f32 + 0.5) / 512.0 - 0.5);
                let direction = Vec3::new(
                    latitude.cos() * longitude.cos(),
                    latitude.sin(),
                    latitude.cos() * longitude.sin(),
                );
                let rgb = (direction + Vec3::ONE) * 10.0;
                panorama
                    .set_color_at(x, y, Color::linear_rgb(rgb.x, rgb.y, rgb.z))
                    .unwrap();
            }
        }
        let (cube, brightness_scale) = panorama_to_cubemap(&panorama, 1);
        assert_eq!(brightness_scale, 1.0);
        for (face, axis) in [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ]
        .into_iter()
        .enumerate()
        {
            let color = cube.get_color_at_3d(0, 0, face as u32).unwrap().to_linear();
            let actual = Vec3::new(color.red, color.green, color.blue);
            let expected = (axis + Vec3::ONE) * 10.0;
            assert!(
                actual.abs_diff_eq(expected, 0.07),
                "face {face}: {actual:?}"
            );
        }
        assert_eq!(
            cube.texture_view_descriptor.unwrap().dimension,
            Some(TextureViewDimension::Cube)
        );
    }

    #[test]
    fn bright_hdr_pixels_stay_finite_and_preserve_radiance() {
        let radiance = [100_000.0_f32, 80_000.0, 40_000.0, 1.0];
        let panorama = Image::new_fill(
            Extent3d {
                width: 4,
                height: 2,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &radiance
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect::<Vec<_>>(),
            TextureFormat::Rgba32Float,
            RenderAssetUsages::all(),
        );
        let (cube, brightness_scale) = panorama_to_cubemap(&panorama, 2);
        for face in 0..6 {
            for y in 0..2 {
                for x in 0..2 {
                    let color = cube.get_color_at_3d(x, y, face).unwrap().to_linear();
                    for (stored, original) in [color.red, color.green, color.blue]
                        .into_iter()
                        .zip(radiance)
                    {
                        assert!(stored.is_finite());
                        assert!((stored * brightness_scale - original).abs() / original < 0.001);
                    }
                    assert_eq!(color.alpha, 1.0);
                }
            }
        }
    }
}
