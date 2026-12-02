pub mod bodies;
mod skybox;
pub use skybox::SkyboxPlugin;
use bevy::{prelude::*};
use bodies::{Body, Sphere};

use crate::bodies::intersect;

const GRAVITY: Vec3 = Vec3::new(0.0, -9.8, 0.0);

#[derive(Resource, Default)]
pub struct Scene {
    bodies: Vec<Body>,
}

impl Scene {
    pub fn new() -> Self {
        Self {
            bodies: vec![],
        }
    }

    pub fn initialize(&mut self) {
        // Small sphere
        let body = bodies::Body {
            position: Vec3::new(0.0, 3.0, 0.0),
            orientation: Quat::from_xyzw(0.0, 0.0, 0.0, 1.0),
            linear_velocity: Vec3::ZERO,
            inv_mass: 1.0,
            shape: Box::new(Sphere::new(1.0)),
        };
        self.bodies.push(body);
        // Ground
        let body = bodies::Body {
            position: Vec3::new(0.0, -1000.0, 0.0),
            orientation: Quat::from_xyzw(0.0, 0.0, 0.0, 1.0),
            linear_velocity: Vec3::ZERO,
            inv_mass: 0.0,
            shape: Box::new(Sphere::new(1000.0)),
        };
        self.bodies.push(body);
    }

    // Per physics frame update.
    pub fn update(&mut self, delta: f32) {
        for body in &mut self.bodies {
            let mass = 1.0 / body.inv_mass;
            let impulse = GRAVITY * mass * delta;
            body.apply_impulse_linear(&impulse);
        }

        for body in &mut self.bodies {
            body.position += body.linear_velocity * delta;
        }

        for i in 0..self.bodies.len() {
            let (left, right) = self.bodies.split_at_mut(i+1);
            let body1 = &mut left[i];
            for body2 in right {
                if body1.inv_mass == 0.0 && body2.inv_mass == 0.0 {
                    continue;
                }
                let mut contact = bodies::Contact::default();
                if intersect(body1, body2, &mut contact) {
                    bodies::resolve_contact(&mut contact);
                }
            }
        }
    }

    // Setup.
    pub fn setup(
        scene: ResMut<Scene>,
        mut commands: Commands,
        mut meshes: ResMut<Assets<Mesh>>,
        mut materials: ResMut<Assets<StandardMaterial>>,
        asset_server: Res<AssetServer>,
    ) {
        commands.spawn((
            Camera3d::default(),
            bevy::camera::Hdr,
            skybox::Panorama(asset_server.load_builder()
                .with_settings(|settings: &mut bevy::image::HdrTextureLoaderSettings| {
                    settings.asset_usage = bevy::asset::RenderAssetUsages::MAIN_WORLD;
                })
                .load("tree_lined_driveway_4k.hdr")),
            Transform::from_xyz(20.0, 25.0, 50.0).looking_at(Vec3::ZERO, Vec3::Y),
        ));
        for (index, body) in scene.bodies.iter().enumerate() {
            body.setup(index, &mut commands, &mut meshes, &mut materials);
        }
    }

    // Sync body transforms to bevy.
    pub fn sync_bodies(
        scene: Res<Scene>,
        mut query: Query<(&bodies::BodyIndex, &mut Transform)>,
    ) {
        for (index, mut transform) in &mut query {
            let body = &scene.bodies[index.0];
            transform.translation = body.position;
            transform.rotation = body.orientation;
        }
    }
}
