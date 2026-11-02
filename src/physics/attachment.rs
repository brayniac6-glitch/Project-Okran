//! Worn physics attachments: a CHARACTER_PHYSICS_ATTACHMENT (an equipped item's "physics
//! attachment": the belt lantern's "lantern hip", the Garru backpack's "Packbeast lantern")
//! swinging from a bone of its wearer, as Kenshi drives it.
//!
//! Specs: F037441 (made for a worn item that has one: its "file male" / "file female" `.phs`,
//! its "bone name", its "material"; F045342 makes the ScythePhysicsT in collision group 3),
//! F026170 (the `.phs` actors made: one named "root" is kinematic, NX_BF_KINEMATIC 0x80, in
//! collision group 7, and is the collection's root (F045249: its index and its bind position);
//! the others are bodies in group 3), F044975 (on load: the root's offset less the bone's bind
//! position, F038921), F044974 (each frame: the root moved to the bone; the meshes and lights
//! put where their actors are).
use crate::ragdoll::{Ragdoll, Template};
use crate::world::Surroundings;
use glam::{Quat, Vec3};
use kenshi_io::phs::{Frame, Phs};

/// A physics attachment hanging from its wearer's bone.
#[derive(Debug, Clone)]
pub struct Attachment {
    pub template: Template,
    pub body: Ragdoll,
    /// The actor named "root" (F026170), held to the bone; none: nothing holds it up.
    pub root: Option<usize>,
    /// The root actor's bind position less the bone's bind position (F045249 then F044975).
    pub offset: Vec3,
    /// Each actor's bind origin (the `.phs` actor's position): its PhysX actor's frame.
    origins: Vec<Vec3>,
    /// The meshes the actors carry (an actor's model offsets): actor, bind frame, mesh file,
    /// scale.
    pub meshes: Vec<(usize, Vec3, Quat, String, Vec3)>,
    /// The actors' lights (F044975: one each, lit with the attachment's "light data"): actor,
    /// bind frame.
    pub lights: Vec<(usize, Vec3, Quat)>,
}

fn frame_rot(f: &Frame) -> Quat {
    // a .phs frame's three vectors are its axes (matrix columns), as the ragdolls read them
    let [a, b, c] = f.rows.map(Vec3::from);
    Quat::from_mat3(&glam::Mat3::from_cols(a, b, c)).normalize()
}

impl Attachment {
    /// The attachment of `phs` at its bind pose for a bone whose bind (model space) position is
    /// `bone_bind`.
    pub fn new(phs: &Phs, bone_bind: Vec3) -> Attachment {
        let template = Template::new(phs);
        // F026170: the actor named "root" (strncmp with 4 characters)
        let root = phs.actors.iter().position(|a| a.name.starts_with("root"));
        let origins: Vec<Vec3> = phs.actors.iter().map(|a| Vec3::from(a.pos)).collect();
        let offset = root.map_or(Vec3::ZERO, |r| origins[r]) - bone_bind;
        let meshes = phs
            .actors
            .iter()
            .enumerate()
            .flat_map(|(i, a)| a.offsets.iter().map(move |(f, mesh, scale)| (i, Vec3::from(f.pos), frame_rot(f), mesh.clone(), Vec3::from(*scale))))
            .collect();
        let lights = phs.actors.iter().enumerate().flat_map(|(i, a)| a.lights.iter().map(move |f| (i, Vec3::from(f.pos), frame_rot(f)))).collect();
        let poses: Vec<(Vec3, Quat)> = template.bodies.iter().map(|b| (b.bind, Quat::IDENTITY)).collect();
        let body = Ragdoll::new(&poses, &[]);
        Attachment { template, body, root, offset, origins, meshes, lights }
    }

    /// @fn F044974
    ///
    /// Where the root actor goes for a bone at world position `bone_at` (Character
    /// Appearance F038827: the node's position plus its turn of the bone's derived position
    /// times the character's size; Kenshi takes the character's own position when that is
    /// zero) turned `bone_turn` (F038829: the node's turn times the bone's derived turn), whose
    /// bind turn is `bone_bind_turn`: the actor turned as the bone's skin (node turn x derived
    /// turn x the binding pose's inverse turn), at the bone plus the bone's turn of the offset.
    /// (as Kenshi) The offset turns with the bone's own turn, not its skin turn, and is not
    /// scaled by the character's size.
    pub fn root_pose(&self, bone_at: Vec3, bone_turn: Quat, bone_bind_turn: Quat) -> (Vec3, Quat) {
        let skin = (bone_turn * bone_bind_turn.inverse()).normalize();
        (bone_at + bone_turn * self.offset, skin)
    }

    /// The pose of actor `i` (its PhysX actor's frame: origin and turn from bind).
    pub fn actor_pose(&self, i: usize) -> Option<(Vec3, Quat)> {
        let (x, q) = self.body.poses().nth(i)?;
        let b = self.template.bodies.get(i)?;
        Some((x + q * (self.origins[i] - b.bind), q))
    }

    /// A frame each tick (F044974): the root held at its pose for the bone (`root_pose`), woken
    /// (NxActor::wakeUp(9), as `Ragdoll::pin` does), and the bodies stepped `dt` among `world`.
    pub fn step(&mut self, dt: f32, bone_at: Vec3, bone_turn: Quat, bone_bind_turn: Quat, world: &dyn Surroundings) {
        if let Some(r) = self.root {
            let (at, q) = self.root_pose(bone_at, bone_turn, bone_bind_turn);
            let com = at + q * (self.template.bodies[r].bind - self.origins[r]);
            self.body.pin(r, com, q);
        }
        self.body.step(&self.template, dt, world);
    }

    /// Put every body at its pose for the bone at once (the attachment made on a character
    /// already standing somewhere): the bind pose carried by the root's move.
    pub fn place(&mut self, bone_at: Vec3, bone_turn: Quat, bone_bind_turn: Quat) {
        let Some(r) = self.root else { return };
        let (at, q) = self.root_pose(bone_at, bone_turn, bone_bind_turn);
        // the rigid move taking the root's bind frame (origin, no turn) to (at, q)
        let t = at - q * self.origins[r];
        let poses: Vec<(Vec3, Quat)> = self.template.bodies.iter().map(|b| (q * b.bind + t, q)).collect();
        self.body = Ragdoll::new(&poses, &[]);
        self.body.fit(&self.template);
    }

    /// The world frame of a place on actor `i` given in bind space (F025960: the actor's pose
    /// times the place's frame on it).
    fn on_actor(&self, i: usize, at: Vec3, turn: Quat) -> Option<(Vec3, Quat)> {
        let (x, q) = self.actor_pose(i)?;
        Some((x + q * (at - self.origins[i]), q * turn))
    }

    /// Each mesh's world frame (F044974): mesh index, position, turn.
    pub fn mesh_poses(&self) -> Vec<(usize, Vec3, Quat)> {
        self.meshes.iter().enumerate().filter_map(|(k, (i, at, turn, _, _))| self.on_actor(*i, *at, *turn).map(|(x, q)| (k, x, q))).collect()
    }

    /// Each light's world frame (F044974's second list): light index, position, turn.
    pub fn light_poses(&self) -> Vec<(usize, Vec3, Quat)> {
        self.lights.iter().enumerate().filter_map(|(k, (i, at, turn))| self.on_actor(*i, *at, *turn).map(|(x, q)| (k, x, q))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Ground;
    use kenshi_io::phs::{Actor, Joint, JointKind, Shape, ShapeKind, Spring};

    const I3: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

    fn actor(name: &str, pos: [f32; 3], kind: ShapeKind, size: [f32; 3], mesh: Option<&str>) -> Actor {
        Actor {
            name: name.into(),
            pos,
            damping: [0.0, 0.05],
            density: 0.0,
            mass: 1.0,
            sleep: [-1.0, -1.0],
            iterations: 4,
            fixed: false,
            no_gravity: false,
            bone_slot: -1,
            bone: String::new(),
            bone_frame: Frame { pos: [0.0; 3], rows: I3 },
            shapes: vec![Shape { frame: Frame { pos, rows: I3 }, kind, size, density: 1.0, mass: 0.0, skin: -1.0 }],
            offsets: mesh.map(|m| (Frame { pos, rows: I3 }, m.to_string(), [1.0; 3])).into_iter().collect(),
            lights: mesh.map(|_| Frame { pos: [pos[0], pos[1] - 1.0, pos[2]], rows: I3 }).into_iter().collect(),
        }
    }

    /// A lantern hanging 2.5 under a root box at the hip (as lantern_belt_01.phs has it).
    fn lantern() -> Phs {
        Phs {
            version: 1.4,
            actors: vec![
                actor("Actor", [1.0, 7.5, 0.0], ShapeKind::Capsule, [0.7, 2.5, 0.7], Some("lantern.mesh")),
                actor("root", [1.0, 10.5, 0.0], ShapeKind::Box, [2.5, 2.0, 2.0], None),
            ],
            joints: vec![Joint {
                frame: Frame { pos: [1.0, 9.0, 0.0], rows: [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]] },
                kind: JointKind::Ball,
                high: 10.0,
                low: 0.0,
                swing: 45.0,
                actors: [0, 1],
                limited: true,
                collide: false,
                springs: [Some(Spring { target: 0.0, spring: 4.0, damper: 8.0 }), Some(Spring { target: 0.0, spring: 1.0, damper: 9.0 }), None],
                projection: (1, 2.0, 0.017),
            }],
            lights: vec![],
        }
    }

    #[test]
    fn the_root_follows_the_bone() {
        let a = Attachment::new(&lantern(), Vec3::new(0.0, 10.0, 0.0));
        assert_eq!(a.root, Some(1));
        assert!((a.offset - Vec3::new(1.0, 0.5, 0.0)).length() < 1e-6);
        let turn = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let (at, q) = a.root_pose(Vec3::new(100.0, 50.0, 0.0), turn, Quat::IDENTITY);
        assert!((at - Vec3::new(100.0, 50.5, -1.0)).length() < 1e-4, "{at}");
        assert!(q.angle_between(turn) < 1e-4);
        // the bind turn taken out of the skin turn, not out of the offset's
        let bind = Quat::from_rotation_x(0.3);
        let (at2, q2) = a.root_pose(Vec3::ZERO, bind, bind);
        assert!(q2.angle_between(Quat::IDENTITY) < 1e-4);
        assert!((at2 - bind * a.offset).length() < 1e-5);
    }

    #[test]
    fn the_lantern_hangs_and_swings_back() {
        let mut a = Attachment::new(&lantern(), Vec3::new(0.0, 10.0, 0.0));
        let world = Ground(|_: f32, _: f32| -1000.0);
        let bone = |x: f32| Vec3::new(x, 10.0, 0.0);
        a.place(bone(0.0), Quat::IDENTITY, Quat::IDENTITY);
        for _ in 0..120 {
            a.step(1.0 / 60.0, bone(0.0), Quat::IDENTITY, Quat::IDENTITY, &world);
        }
        let hang = a.actor_pose(0).unwrap().0;
        let root = a.actor_pose(1).unwrap().0;
        assert!((root - Vec3::new(1.0, 10.5, 0.0)).length() < 1e-3, "{root}");
        assert!(hang.y < root.y - 2.0, "the lantern hangs under the root: {hang} / {root}");
        // the bone sets off along +x: the lantern lags behind it
        for k in 1..4 {
            a.step(1.0 / 60.0, bone(k as f32 * 2.0), Quat::IDENTITY, Quat::IDENTITY, &world);
        }
        let (hang, root) = (a.actor_pose(0).unwrap().0, a.actor_pose(1).unwrap().0);
        assert!(hang.x < root.x - 0.2, "it trails: {hang} / {root}");
        // the mesh rides on its actor
        let m = a.mesh_poses();
        assert_eq!(m.len(), 1);
        assert!((m[0].1 - hang).length() < 1e-4);
        let l = a.light_poses();
        let q = a.actor_pose(0).unwrap().1;
        assert!((l[0].1 - (hang + q * Vec3::new(0.0, -1.0, 0.0))).length() < 1e-4);
    }
}
