//! Oriented boxes against the buildings' collision: what PhysX's overlapOBBShapes answers
//! (NxScene vtable +0x398, which the build mode's footprint test F036171 asks with each of a
//! preview's footprint boxes). (stand-in) PhysX tests each shape against the box exactly; here
//! each convex solid (box, sphere, capsule, hull, and each triangle of a mesh) is tested by GJK
//! on the two shapes' support points, which answers the same for convex shapes.
use crate::world::{Solid, Solids};
use glam::{Affine3A, Mat3, Vec3};

/// A box: its centre, half extents along its own axes, and its axes (the columns of `rot`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Obb {
    pub centre: Vec3,
    pub half: Vec3,
    pub rot: Mat3,
}

impl Obb {
    fn support(&self, d: Vec3) -> Vec3 {
        let mut p = self.centre;
        for (axis, h) in [(self.rot.x_axis, self.half.x), (self.rot.y_axis, self.half.y), (self.rot.z_axis, self.half.z)] {
            p += axis * if d.dot(axis) >= 0.0 { h } else { -h };
        }
        p
    }

    /// The box's bounds.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let a = Mat3::from_cols(self.rot.x_axis.abs(), self.rot.y_axis.abs(), self.rot.z_axis.abs());
        let r = a * self.half;
        (self.centre - r, self.centre + r)
    }
}

/// Whether box `b` overlaps solid `s` placed by `frame` (its own frame to the world; it may scale).
pub fn obb_solid(b: &Obb, frame: &Affine3A, s: &Solid, hull: &[Vec3]) -> bool {
    let m = Mat3::from(frame.matrix3);
    let mt = m.transpose();
    let t = Vec3::from(frame.translation);
    let world = |p: Vec3| m * p + t;
    match s {
        Solid::Box(h) => {
            let h = *h;
            gjk(b, |d| {
                let l = mt * d;
                world(Vec3::new(h.x.copysign(l.x), h.y.copysign(l.y), h.z.copysign(l.z)))
            })
        }
        Solid::Sphere(r) => gjk(b, |d| world((mt * d).normalize_or(Vec3::Y) * *r)),
        Solid::Capsule { half, radius } => gjk(b, |d| {
            let l = mt * d;
            world(Vec3::new(0.0, half.copysign(l.y), 0.0) + l.normalize_or(Vec3::Y) * *radius)
        }),
        Solid::Convex(_) => {
            if hull.is_empty() {
                return false;
            }
            gjk(b, |d| {
                let l = mt * d;
                world(*hull.iter().max_by(|a, c| a.dot(l).total_cmp(&c.dot(l))).unwrap())
            })
        }
        Solid::Mesh(mesh) => {
            // the triangles under the box's bounds (in the mesh's frame)
            let inv = frame.inverse();
            let (lo, hi) = b.bounds();
            let (mut llo, mut lhi) = (Vec3::MAX, Vec3::MIN);
            for k in 0..8 {
                let c = Vec3::new(if k & 1 == 0 { lo.x } else { hi.x }, if k & 2 == 0 { lo.y } else { hi.y }, if k & 4 == 0 { lo.z } else { hi.z });
                let p = inv.transform_point3(c);
                llo = llo.min(p);
                lhi = lhi.max(p);
            }
            mesh.triangles().iter().any(|tri| {
                let (tlo, thi) = (tri[0].min(tri[1]).min(tri[2]), tri[0].max(tri[1]).max(tri[2]));
                if tlo.cmpgt(lhi).any() || thi.cmplt(llo).any() {
                    return false;
                }
                let w = tri.map(world);
                gjk(b, |d| *w.iter().max_by(|a, c| a.dot(d).total_cmp(&c.dot(d))).unwrap())
            })
        }
    }
}

/// Whether boxes `a` and `b` overlap, touching included: PhysX's NxBoxBoxIntersect (NxUtilLib
/// vtable +400, full test), by the separating axis test on their 15 axes.
pub fn obb_obb(a: &Obb, b: &Obb) -> bool {
    let aa = [a.rot.x_axis, a.rot.y_axis, a.rot.z_axis];
    let ba = [b.rot.x_axis, b.rot.y_axis, b.rot.z_axis];
    let d = b.centre - a.centre;
    let reach = |o: &Obb, axes: &[Vec3; 3], l: Vec3| (axes[0].dot(l)).abs() * o.half.x + (axes[1].dot(l)).abs() * o.half.y + (axes[2].dot(l)).abs() * o.half.z;
    let apart = |l: Vec3| l.length_squared() > 1e-10 && d.dot(l).abs() > reach(a, &aa, l) + reach(b, &ba, l);
    if aa.iter().chain(ba.iter()).any(|&l| apart(l)) {
        return false;
    }
    !aa.iter().any(|&x| ba.iter().any(|&y| apart(x.cross(y))))
}

/// Whether box `b` overlaps any of the solids of collision `solids` placed by `frame`.
pub fn obb_solids(b: &Obb, frame: &Affine3A, solids: &Solids) -> bool {
    solids.items.iter().enumerate().any(|(k, (pose, s, _))| obb_solid(b, &(*frame * *pose), s, &solids.hulls[k]))
}

/// GJK: whether the box and the convex shape with support function `sup` share a point.
fn gjk(b: &Obb, sup: impl Fn(Vec3) -> Vec3) -> bool {
    let support = |d: Vec3| sup(d) - b.support(-d);
    let mut d = sup(Vec3::X) - b.centre;
    if d.length_squared() < 1e-12 {
        d = Vec3::X;
    }
    let mut simplex: Vec<Vec3> = vec![support(d)];
    d = -simplex[0];
    for _ in 0..64 {
        if d.length_squared() < 1e-12 {
            return true;
        }
        let a = support(d);
        if a.dot(d) < 0.0 {
            return false;
        }
        simplex.push(a);
        if next(&mut simplex, &mut d) {
            return true;
        }
    }
    true
}

/// The simplex cut to the part nearest the origin and the next way to look; true when it holds
/// the origin.
fn next(s: &mut Vec<Vec3>, d: &mut Vec3) -> bool {
    match s.len() {
        2 => {
            let (a, b) = (s[1], s[0]);
            let ab = b - a;
            let ao = -a;
            if ab.dot(ao) > 0.0 {
                *d = ab.cross(ao).cross(ab);
                if d.length_squared() < 1e-12 {
                    // the origin on the segment
                    return true;
                }
            } else {
                *s = vec![a];
                *d = ao;
            }
            false
        }
        3 => {
            let (a, b, c) = (s[2], s[1], s[0]);
            let (ab, ac, ao) = (b - a, c - a, -a);
            let abc = ab.cross(ac);
            if abc.cross(ac).dot(ao) > 0.0 {
                if ac.dot(ao) > 0.0 {
                    *s = vec![c, a];
                    *d = ac.cross(ao).cross(ac);
                } else {
                    *s = vec![b, a];
                    return next(s, d);
                }
            } else if ab.cross(abc).dot(ao) > 0.0 {
                *s = vec![b, a];
                return next(s, d);
            } else {
                let side = abc.dot(ao);
                if side.abs() < 1e-9 {
                    // the origin in the triangle's plane, inside it
                    return true;
                }
                if side > 0.0 {
                    *d = abc;
                } else {
                    *s = vec![b, c, a];
                    *d = -abc;
                }
            }
            false
        }
        4 => {
            let (a, b, c, dd) = (s[3], s[2], s[1], s[0]);
            let ao = -a;
            let (ab, ac, ad) = (b - a, c - a, dd - a);
            let abc = ab.cross(ac);
            let acd = ac.cross(ad);
            let adb = ad.cross(ab);
            if abc.dot(ao) > 0.0 {
                *s = vec![c, b, a];
                return next(s, d);
            }
            if acd.dot(ao) > 0.0 {
                *s = vec![dd, c, a];
                return next(s, d);
            }
            if adb.dot(ao) > 0.0 {
                *s = vec![b, dd, a];
                return next(s, d);
            }
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(at: Vec3) -> Obb {
        Obb { centre: at, half: Vec3::splat(1.0), rot: Mat3::IDENTITY }
    }

    #[test]
    fn boxes_meet_by_separating_axes() {
        assert!(obb_obb(&unit(Vec3::ZERO), &unit(Vec3::new(1.9, 0.0, 0.0))));
        assert!(!obb_obb(&unit(Vec3::ZERO), &unit(Vec3::new(2.1, 0.0, 0.0))));
        // turned 45 degrees: its corner reaches sqrt(2) along x
        let turned = Obb { rot: Mat3::from_rotation_y(std::f32::consts::FRAC_PI_4), ..unit(Vec3::new(2.3, 0.0, 0.0)) };
        assert!(obb_obb(&unit(Vec3::ZERO), &turned));
        let turned = Obb { centre: Vec3::new(2.5, 0.0, 0.0), ..turned };
        assert!(!obb_obb(&unit(Vec3::ZERO), &turned));
    }

    #[test]
    fn boxes_touch_or_not() {
        let s = Solid::Box(Vec3::splat(1.0));
        let id = Affine3A::IDENTITY;
        assert!(obb_solid(&unit(Vec3::new(1.5, 0.0, 0.0)), &id, &s, &[]));
        assert!(!obb_solid(&unit(Vec3::new(2.5, 0.0, 0.0)), &id, &s, &[]));
        // turned 45 degrees: its corner reaches 1.414 out
        let r = Mat3::from_rotation_y(std::f32::consts::FRAC_PI_4);
        let b = Obb { centre: Vec3::new(2.3, 0.0, 0.0), half: Vec3::splat(1.0), rot: r };
        assert!(obb_solid(&b, &id, &s, &[]));
        let b = Obb { centre: Vec3::new(2.5, 0.0, 0.0), half: Vec3::splat(1.0), rot: r };
        assert!(!obb_solid(&b, &id, &s, &[]));
        // a scaled frame
        let big = Affine3A::from_scale(Vec3::splat(2.0));
        assert!(obb_solid(&unit(Vec3::new(2.5, 0.0, 0.0)), &big, &s, &[]));
        // one inside the other
        assert!(obb_solid(&Obb { centre: Vec3::ZERO, half: Vec3::splat(0.1), rot: Mat3::IDENTITY }, &id, &s, &[]));
        assert!(obb_solid(&Obb { centre: Vec3::ZERO, half: Vec3::splat(10.0), rot: Mat3::IDENTITY }, &id, &s, &[]));
    }

    #[test]
    fn round_shapes() {
        let id = Affine3A::IDENTITY;
        let s = Solid::Sphere(1.0);
        assert!(obb_solid(&unit(Vec3::new(1.9, 0.0, 0.0)), &id, &s, &[]));
        assert!(!obb_solid(&unit(Vec3::new(1.8, 1.8, 0.0)), &id, &s, &[]));
        let c = Solid::Capsule { half: 2.0, radius: 0.5 };
        assert!(obb_solid(&unit(Vec3::new(0.0, 3.2, 0.0)), &id, &c, &[]));
        assert!(!obb_solid(&unit(Vec3::new(1.6, 0.0, 0.0)), &id, &c, &[]));
    }
}
