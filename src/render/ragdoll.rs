//! Ragdolls on characters: a race's ragdoll file (F039259: "male ragdoll" / "female ragdoll")
//! bound to the skeleton, started from the pose last drawn, and its bodies turned back into the
//! joints' local transforms.
use bevy::math::{Affine3A, Quat, Vec3};
use bevy::prelude::*;
use kenshi_anim::Rig;
use kenshi_io::phs::Phs;
use kenshi_physics::ragdoll::{Ragdoll, Template};

/// A ragdoll file bound to a skeleton.
pub struct RagdollRig {
    pub template: Template,
    /// Per body: the bone it moves, and the body's frame in that bone's.
    bodies: Vec<Option<(usize, Affine3A)>>,
    /// Per bone: the body moving it.
    driven: Vec<Option<usize>>,
    /// Bones parents first.
    order: Vec<usize>,
    /// Per bone: its parent.
    parents: Vec<Option<usize>>,
}

fn affine(l: &kenshi_anim::Local) -> Affine3A {
    Affine3A::from_scale_rotation_translation(l.scale, l.rotation, l.translation)
}

impl RagdollRig {
    pub fn new(phs: &Phs, rig: &Rig) -> RagdollRig {
        let template = Template::new(phs);
        let n = rig.names.len();
        // parents first
        let mut order = Vec::with_capacity(n);
        let mut placed = vec![false; n];
        while order.len() < n {
            let before = order.len();
            for k in 0..n {
                if !placed[k] && rig.parents[k].is_none_or(|p| placed[p]) {
                    placed[k] = true;
                    order.push(k);
                }
            }
            if order.len() == before {
                break;
            }
        }
        // bind globals in the skeleton's space, which the ragdoll file shares
        let mut bind = vec![Affine3A::IDENTITY; n];
        for &k in &order {
            let l = affine(&rig.bind[k]);
            bind[k] = rig.parents[k].map_or(l, |p| bind[p] * l);
        }
        let mut driven = vec![None; n];
        let bodies = template
            .bodies
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let k = rig.names.iter().position(|x| x == &b.bone)?;
                driven[k] = Some(i);
                Some((k, bind[k].inverse() * Affine3A::from_translation(b.bind)))
            })
            .collect();
        RagdollRig { template, bodies, driven, order, parents: rig.parents.clone() }
    }

    /// The body moving bone `k`, if any.
    pub fn body_of_bone(&self, k: usize) -> Option<usize> {
        self.driven.get(k).copied().flatten()
    }

    /// The number of bodies.
    pub fn body_count(&self) -> usize {
        self.bodies.len()
    }

    /// @fn F044940
    ///
    /// Each bone's frame for its body: where the bone is and its derived orientation. Kenshi
    /// places a ragdoll part from Ogre's _getDerivedPosition / _getDerivedOrientation of its
    /// bone, which Ogre keeps apart from the bone's size, so a lost limb's bones sized to
    /// nothing (F037414) still have their orientation (the parent's derived orientation times
    /// the bone's own). Here a bone whose world transform keeps its scale is that transform
    /// as before; one sized to nothing (its matrix has no rotation left to read) is its
    /// position with that derived orientation, unscaled (F044940 scales by the entity's node
    /// only, never the bone's size).
    fn frames(&self, bones: &[Affine3A], locals: &[Transform]) -> Vec<Affine3A> {
        let n = bones.len();
        let mut turn = vec![Quat::IDENTITY; n];
        let mut out = bones.to_vec();
        for &k in &self.order {
            if k >= n {
                continue;
            }
            let (s, r, t) = bones[k].to_scale_rotation_translation();
            if s.min_element() > 1e-6 && r.is_finite() {
                turn[k] = r;
            } else {
                let up = self.parents.get(k).copied().flatten().filter(|&p| p < n).map_or(Quat::IDENTITY, |p| turn[p]);
                turn[k] = (up * locals.get(k).map_or(Quat::IDENTITY, |l| l.rotation)).normalize();
                out[k] = Affine3A::from_rotation_translation(turn[k], t);
            }
        }
        out
    }

    /// Body `i`'s world pose (centre of mass, rotation from bind) where the bones' world
    /// transforms (and their joints' `locals`) put it (F044940).
    pub fn body_pose(&self, i: usize, bones: &[Affine3A], locals: &[Transform]) -> Option<(Vec3, Quat)> {
        let (k, off) = self.bodies.get(i).copied().flatten()?;
        bones.get(k)?;
        let frames = self.frames(bones, locals);
        let (_, r, t) = (frames[k] * off).to_scale_rotation_translation();
        Some((t, r))
    }

    /// The body moving the skeleton's root bone, and that body's frame in the bone's.
    pub fn root_body(&self) -> Option<(usize, Affine3A)> {
        let root = *self.order.first()?;
        let i = self.driven[root]?;
        Some((i, self.bodies[i]?.1))
    }

    /// @fn F044944
    ///
    /// A ragdoll whose bodies sit where the bones' world transforms (and their joints'
    /// `locals`) put them (F044940 for each part), all moving at `velocity`: one whose x or z is
    /// NaN starts still.
    pub fn start(&self, bones: &[Affine3A], locals: &[Transform], velocity: Vec3) -> Ragdoll {
        let velocity = if velocity.x.is_nan() || velocity.z.is_nan() { Vec3::ZERO } else { velocity };
        let bones = self.frames(bones, locals);
        let poses: Vec<(Vec3, Quat)> = self
            .bodies
            .iter()
            .zip(&self.template.bodies)
            .map(|(b, def)| match b {
                Some((k, off)) => {
                    let (_, r, t) = (bones[*k] * *off).to_scale_rotation_translation();
                    (t, r)
                }
                None => (def.bind, Quat::IDENTITY),
            })
            .collect();
        let vel = vec![velocity; poses.len()];
        let mut r = Ragdoll::new(&poses, &vel);
        r.fit(&self.template);
        r
    }

    /// The joints' local transforms: bones with a body where it lies, the rest as `locals`
    /// (the pose when it went limp) under their parents; `root_parent` is the world transform
    /// the root bone hangs from.
    pub fn locals(&self, r: &Ragdoll, root_parent: Affine3A, parents: &[Option<usize>], locals: &[Transform]) -> Vec<Transform> {
        let poses: Vec<(Vec3, Quat)> = r.poses().collect();
        let n = parents.len();
        let mut world = vec![Affine3A::IDENTITY; n];
        let mut out = locals.to_vec();
        for &k in &self.order {
            let up = parents[k].map_or(root_parent, |p| world[p]);
            let body = self.driven[k].and_then(|i| Some((i, self.bodies[i]?.1)));
            world[k] = match body {
                Some((i, off)) => {
                    let (x, q) = poses[i];
                    let w = Affine3A::from_rotation_translation(q, x) * off.inverse();
                    let (s, r, t) = (up.inverse() * w).to_scale_rotation_translation();
                    out[k] = Transform { translation: t, rotation: r.normalize(), scale: s };
                    w
                }
                None => up * locals[k].compute_affine(),
            };
        }
        out
    }
}

/// Joint transforms that replace (`weight` 1) or blend over the animation's: on every bone, or
/// only on those listed in `only`.
#[derive(Component, Clone)]
pub struct PoseOverride {
    pub locals: Vec<Transform>,
    pub weight: f32,
    pub only: Vec<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two bones in a line; the second sized to nothing as a lost limb's (F037414).
    fn rig_of_two() -> (Rig, Phs) {
        use kenshi_io::phs::{Actor, Frame, Shape, ShapeKind};
        let local = |y: f32| kenshi_anim::Local { translation: Vec3::new(0.0, y, 0.0), rotation: Quat::IDENTITY, scale: Vec3::ONE };
        let rig = Rig {
            names: vec!["Bip01 L UpperArm".to_string(), "Bip01 L Forearm".to_string()],
            handles: vec![0, 1],
            parents: vec![None, Some(0)],
            bind: vec![local(0.0), local(3.0)],
        };
        let frame = |y: f32| Frame { pos: [0.0, y, 0.0], rows: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] };
        let actor = |name: &str, y: f32| Actor {
            name: name.into(),
            pos: [0.0, y + 1.0, 0.0],
            damping: [0.0, 0.05],
            density: 1.0,
            mass: 0.0,
            sleep: [-1.0, -1.0],
            iterations: 4,
            fixed: false,
            no_gravity: false,
            bone_slot: 0,
            bone: name.into(),
            bone_frame: frame(y),
            offsets: Vec::new(),
            lights: Vec::new(),
            shapes: vec![Shape { frame: frame(y + 1.0), kind: ShapeKind::Capsule, size: [0.5, 2.0, 0.5], density: 1.0, mass: 0.0, skin: -1.0 }],
        };
        let phs = Phs { version: 1.4, actors: vec![actor("Bip01 L UpperArm", 0.0), actor("Bip01 L Forearm", 3.0)], joints: vec![], lights: vec![] };
        (rig, phs)
    }

    #[test]
    fn a_lost_limb_starts_a_ragdoll_with_no_nan() {
        let (rig, phs) = rig_of_two();
        let r = RagdollRig::new(&phs, &rig);
        let turn = Quat::from_rotation_z(0.4);
        let locals = [Transform::from_rotation(turn), Transform { translation: Vec3::new(0.0, 3.0, 0.0), rotation: Quat::from_rotation_x(0.3), scale: Vec3::ZERO }];
        let upper = Affine3A::from_rotation_translation(turn, Vec3::new(1.0, 10.0, 2.0));
        // the forearm sized to nothing: its world transform keeps no rotation
        let fore = Affine3A::from_scale_rotation_translation(Vec3::ZERO, turn * locals[1].rotation, upper.transform_point3(Vec3::new(0.0, 3.0, 0.0)));
        let bones = [upper, fore];
        // before F044940's derived orientation, the forearm's body turned NaN
        let (_, naive, _) = (fore * Affine3A::from_translation(Vec3::Y)).to_scale_rotation_translation();
        assert!(!naive.is_finite());
        let doll = r.start(&bones, &locals, Vec3::new(f32::NAN, 0.0, 1.0));
        for (x, q) in doll.poses() {
            assert!(x.is_finite() && q.is_finite(), "{x} {q}");
        }
        let (x, q) = r.body_pose(1, &bones, &locals).unwrap();
        assert!(x.is_finite() && q.is_finite());
        // its derived orientation: the upper arm's times its own
        assert!(q.angle_between(turn * locals[1].rotation) < 1e-3, "{q}");
        assert_eq!(doll.speeds().0, 0.0);
    }
}
