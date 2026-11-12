//! The placement of a block reference: the 2D affine map that takes a point
//! in a block definition's own coordinates to where an INSERT of that block
//! puts it in the drawing.
//!
//! Every consumer that follows an INSERT into its block -- a renderer, a
//! pointer, an editor -- needs this same map and needs nested references to
//! compose the same way, so it lives with the model rather than in each of
//! them. It is arithmetic on the INSERT's own fields (DXF 10/20/30, 41/42,
//! 50, 210) and nothing else; there is no guessing in it.

use crate::model::{InsertEntity, Point2D, Point3D};
use crate::ocs::Ocs;
use serde::{Deserialize, Serialize};

/// Relative tolerance under which a placement's linear part counts as a
/// similarity (see [`Affine2::similarity_scale`]). Composing exact
/// similarities in floating point leaves residues of this order; a real
/// shear or per-axis scale is many orders larger.
const SIMILARITY_TOLERANCE: f64 = 1e-9;

/// A 2D affine map, `world = [a c; b d] · local + [e f]`: the six numbers of
/// an SVG `matrix(a b c d e f)`, in that order and with that meaning.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Affine2 {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl Affine2 {
    /// Leaves every point where it is.
    pub const IDENTITY: Affine2 = Affine2 {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    /// The placement an INSERT applies to the entities of a block whose base
    /// point is `base_point` ([`BlockRecord::base_point`](crate::tables::BlockRecord::base_point)),
    /// in the INSERT's own plane: take the base point to the origin, scale by
    /// the per-axis factors, rotate, then translate to the insertion point --
    /// the DXF order, which puts the block's base point on the insertion
    /// point. The `z` components (43, 30, and the base point's) are not part
    /// of a 2D placement and are ignored. With the default extrusion this is
    /// the placement in the world; otherwise
    /// [`InsertEntity::world_transform`] takes the plane into account.
    pub fn from_insert(insert: &InsertEntity, base_point: Point3D) -> Affine2 {
        let m = Affine2::placement(
            Point2D {
                x: insert.insertion_point.x,
                y: insert.insertion_point.y,
            },
            insert.scale.x,
            insert.scale.y,
            insert.rotation,
        );
        let (bx, by) = (base_point.x, base_point.y);
        Affine2 {
            e: m.e - (m.a * bx + m.c * by),
            f: m.f - (m.b * bx + m.d * by),
            ..m
        }
    }

    /// Scale by `(x_scale, y_scale)`, rotate by `rotation` radians, then
    /// translate to `insertion_point`.
    pub fn placement(
        insertion_point: Point2D,
        x_scale: f64,
        y_scale: f64,
        rotation: f64,
    ) -> Affine2 {
        let (sin, cos) = rotation.sin_cos();
        Affine2 {
            a: x_scale * cos,
            b: x_scale * sin,
            c: -y_scale * sin,
            d: y_scale * cos,
            e: insertion_point.x,
            f: insertion_point.y,
        }
    }

    /// Where this map puts `p`.
    pub fn apply(&self, p: Point2D) -> Point2D {
        Point2D {
            x: self.a * p.x + self.c * p.y + self.e,
            y: self.b * p.x + self.d * p.y + self.f,
        }
    }

    /// First this map, then `outer`. Exact for every pair of affine maps:
    /// a nested block's placement is its own INSERT's placement followed by
    /// the placement of the INSERT that placed its parent, and so on up.
    pub fn then(&self, outer: &Affine2) -> Affine2 {
        Affine2 {
            a: outer.a * self.a + outer.c * self.b,
            b: outer.b * self.a + outer.d * self.b,
            c: outer.a * self.c + outer.c * self.d,
            d: outer.b * self.c + outer.d * self.d,
            e: outer.a * self.e + outer.c * self.f + outer.e,
            f: outer.b * self.e + outer.d * self.f + outer.f,
        }
    }

    /// The determinant of the linear part: negative for a mirrored
    /// placement, zero for one that flattens the block.
    pub fn determinant(&self) -> f64 {
        self.a * self.d - self.b * self.c
    }

    /// `Some(s)` when the linear part is a rotation scaled uniformly by
    /// `s > 0` -- no mirroring, no shear, no per-axis scale -- which is
    /// exactly when a circle placed through this map is still a circle (of
    /// radius `r · s`) and an angle is still an angle (offset by
    /// [`rotation`](Self::rotation)). `None` otherwise: what such a
    /// placement does to a circle is not this type's to say.
    pub fn similarity_scale(&self) -> Option<f64> {
        let det = self.determinant();
        if det <= 0.0 {
            return None;
        }
        let la = (self.a * self.a + self.b * self.b).sqrt();
        let lb = (self.c * self.c + self.d * self.d).sqrt();
        let dot = self.a * self.c + self.b * self.d;
        if dot.abs() > SIMILARITY_TOLERANCE * la * lb
            || (la - lb).abs() > SIMILARITY_TOLERANCE * la.max(lb)
        {
            return None;
        }
        Some(det.sqrt())
    }

    /// The rotation of the linear part, in radians, as the angle the local
    /// x axis is turned by.
    pub fn rotation(&self) -> f64 {
        self.b.atan2(self.a)
    }
}

impl InsertEntity {
    /// The placement this reference applies to the entities of its block,
    /// whose base point is `base_point`, in its own plane. See
    /// [`Affine2::from_insert`].
    pub fn transform(&self, base_point: Point3D) -> Affine2 {
        Affine2::from_insert(self, base_point)
    }

    /// Where this reference puts the entities of its block, whose base point
    /// is `base_point`, in the world's XY: the placement in its own plane,
    /// then that plane taken to the world ([`Ocs::flat_map`]) -- a mirror
    /// copy's reverses the world x. `None` when the plane is tilted out of
    /// the world's, or the extrusion names no plane: no 2D map places the
    /// block exactly then.
    pub fn world_transform(&self, base_point: Point3D) -> Option<Affine2> {
        let plane = Ocs::of(self.extrusion)?.flat_map()?;
        Some(self.transform(base_point).then(&plane))
    }

    /// The `(column, row)` of each placement this reference makes of its
    /// block, row by row: the one placement of a reference with no grid, each
    /// distinct cell of a grid ([`InsertArray::cells`]), none for a grid with
    /// no cell.
    pub fn cells(&self) -> impl Iterator<Item = (u32, u32)> {
        let grid = self.array;
        let single = grid.is_none().then_some((0, 0));
        single
            .into_iter()
            .chain(grid.into_iter().flat_map(|grid| grid.cells()))
    }

    /// [`world_transform`](Self::world_transform) of the cell at `column` and
    /// `row` of this reference's grid ([`InsertEntity::array`]): the
    /// placement of the reference itself, moved by the cell's offset, which
    /// is turned with the reference's rotation and not scaled. Cell `(0, 0)`
    /// is the reference's own placement, and any cell of a reference with no
    /// grid is the same one. `None` as for `world_transform`.
    pub fn world_transform_at(
        &self,
        base_point: Point3D,
        column: u32,
        row: u32,
    ) -> Option<Affine2> {
        let plane = Ocs::of(self.extrusion)?.flat_map()?;
        let mut own = self.transform(base_point);
        let offset = self.cell_offset(column, row);
        own.e += offset.x;
        own.f += offset.y;
        Some(own.then(&plane))
    }

    /// Where the cell at `column` and `row` of this reference's grid lies
    /// from the reference's own insertion point, in the reference's own
    /// plane: the spacings, turned with the reference's rotation and not
    /// scaled. Zero for a reference with no grid.
    pub fn cell_offset(&self, column: u32, row: u32) -> Point2D {
        let Some(array) = &self.array else {
            return Point2D { x: 0.0, y: 0.0 };
        };
        let (dx, dy) = (
            f64::from(column) * array.column_spacing,
            f64::from(row) * array.row_spacing,
        );
        let (sin, cos) = self.rotation.sin_cos();
        Point2D {
            x: cos * dx - sin * dy,
            y: sin * dx + cos * dy,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: Point3D = Point3D {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    use crate::model::Point3D;
    use std::f64::consts::FRAC_PI_2;

    fn p(x: f64, y: f64) -> Point2D {
        Point2D { x, y }
    }

    #[test]
    fn the_identity_leaves_a_point_where_it_is() {
        assert_eq!(Affine2::IDENTITY.apply(p(3.0, -4.0)), p(3.0, -4.0));
        assert_eq!(Affine2::IDENTITY.similarity_scale(), Some(1.0));
        assert_eq!(Affine2::IDENTITY.rotation(), 0.0);
    }

    #[test]
    fn a_placement_scales_then_rotates_then_translates() {
        let t = Affine2::placement(p(100.0, 100.0), 2.0, 2.0, FRAC_PI_2);
        let q = t.apply(p(10.0, 0.0));
        assert!((q.x - 100.0).abs() < 1e-12 && (q.y - 120.0).abs() < 1e-12);
        assert!((t.similarity_scale().unwrap() - 2.0).abs() < 1e-12);
        assert!((t.rotation() - FRAC_PI_2).abs() < 1e-12);
    }

    #[test]
    fn three_nested_placements_compose_to_the_declared_world_position() {
        // A line (0,0)-(10,0) in block C; C placed in B at (5,0) turned a
        // quarter; B placed in A at the origin scaled 2; A placed in the
        // drawing at (100,100).
        let c_in_b = Affine2::placement(p(5.0, 0.0), 1.0, 1.0, FRAC_PI_2);
        let b_in_a = Affine2::placement(p(0.0, 0.0), 2.0, 2.0, 0.0);
        let a_in_world = Affine2::placement(p(100.0, 100.0), 1.0, 1.0, 0.0);
        let world = c_in_b.then(&b_in_a).then(&a_in_world);
        let start = world.apply(p(0.0, 0.0));
        let end = world.apply(p(10.0, 0.0));
        assert!((start.x - 110.0).abs() < 1e-12 && (start.y - 100.0).abs() < 1e-12);
        assert!((end.x - 110.0).abs() < 1e-12 && (end.y - 120.0).abs() < 1e-12);
        assert!((world.similarity_scale().unwrap() - 2.0).abs() < 1e-12);
    }

    #[test]
    fn then_is_composition_for_any_pair_of_maps() {
        let inner = Affine2 {
            a: 1.5,
            b: 0.25,
            c: -0.5,
            d: 2.0,
            e: 3.0,
            f: -1.0,
        };
        let outer = Affine2 {
            a: 0.0,
            b: -1.0,
            c: 1.0,
            d: 0.0,
            e: 10.0,
            f: 20.0,
        };
        let q = p(7.0, -2.0);
        let composed = inner.then(&outer).apply(q);
        let stepwise = outer.apply(inner.apply(q));
        assert!((composed.x - stepwise.x).abs() < 1e-12);
        assert!((composed.y - stepwise.y).abs() < 1e-12);
    }

    fn insert(at: Point3D, rotation: f64, extrusion: Point3D) -> InsertEntity {
        use crate::model::{Confidence, EntityCommon, EntityId, Origin, Ref};
        InsertEntity {
            common: EntityCommon {
                id: EntityId::new(1),
                origin: Origin::Vector,
                confidence: Confidence::High,
                source_handle: Ref::Absent,
                layer: Ref::Resolved("0".to_string()),
                color_index: 256,
                true_color: None,
                invisible: false,
                linetype: crate::model::EntityLinetype::ByLayer,
                linetype_scale: 1.0,
                lineweight: Some(-1),
                transparency: Some(0),
            },
            block_name: Ref::Resolved("B".to_string()),
            insertion_point: at,
            scale: Point3D {
                x: 1.0,
                y: 1.0,
                z: 1.0,
            },
            rotation,
            attribs: Vec::new(),
            extrusion,
            array: None,
            clip: None,
        }
    }

    fn v(x: f64, y: f64, z: f64) -> Point3D {
        Point3D { x, y, z }
    }

    fn close(a: Point2D, b: Point2D) -> bool {
        (a.x - b.x).abs() < 1e-12 && (a.y - b.y).abs() < 1e-12
    }

    const WORLD_Z: Point3D = Point3D {
        x: 0.0,
        y: 0.0,
        z: 1.0,
    };

    #[test]
    fn an_insert_with_the_usual_normal_is_placed_in_the_world_axes() {
        let i = insert(v(10.0, 5.0, 3.0), FRAC_PI_2, WORLD_Z);
        assert_eq!(
            i.world_transform(ORIGIN),
            Some(Affine2::placement(p(10.0, 5.0), 1.0, 1.0, FRAC_PI_2))
        );
    }

    #[test]
    fn a_mirrored_insert_lands_across_the_y_axis() {
        // The OCS of normal (0, 0, -1) has its x axis along world -x: the
        // stated insertion point (10, 5) is (-10, 5) in the world, and a
        // block point one unit along the block's x axis goes one unit
        // further left.
        let t = insert(v(10.0, 5.0, 0.0), 0.0, v(0.0, 0.0, -1.0))
            .world_transform(ORIGIN)
            .unwrap();
        assert!(close(t.apply(p(0.0, 0.0)), p(-10.0, 5.0)));
        assert!(close(t.apply(p(1.0, 0.0)), p(-11.0, 5.0)));
        assert!(t.determinant() < 0.0, "a mirror image");
        // Turned a quarter in its OCS, the block's x axis runs up the world
        // y axis still, since the mirror leaves y alone.
        let t = insert(v(10.0, 5.0, 0.0), FRAC_PI_2, v(0.0, 0.0, -1.0))
            .world_transform(ORIGIN)
            .unwrap();
        assert!(close(t.apply(p(1.0, 0.0)), p(-10.0, 6.0)));
        // A stated normal that is not of unit length names the same OCS.
        let long = insert(v(10.0, 5.0, 0.0), 0.0, v(0.0, 0.0, -4.0))
            .world_transform(ORIGIN)
            .unwrap();
        assert!(close(long.apply(p(1.0, 0.0)), p(-11.0, 5.0)));
    }

    #[test]
    fn a_tilted_insert_has_no_world_placement() {
        // Normal (1, 0, 0): the block's y axis points straight up out of the
        // world's XY. Seen from above, a block point's place depends on its
        // own z too, which a 2D map cannot take -- so there is none.
        assert_eq!(
            insert(v(0.0, 0.0, 7.0), 0.0, v(1.0, 0.0, 0.0)).world_transform(ORIGIN),
            None
        );
    }

    #[test]
    fn a_normal_that_is_not_a_direction_has_no_world_placement() {
        for bad in [v(0.0, 0.0, 0.0), v(f64::NAN, 0.0, 1.0)] {
            assert_eq!(
                insert(v(10.0, 5.0, 0.0), 0.3, bad).world_transform(ORIGIN),
                None
            );
        }
    }

    #[test]
    fn a_mirrored_block_inside_a_mirrored_block_is_the_right_way_round_again() {
        let inner = insert(v(1.0, 0.0, 0.0), 0.0, v(0.0, 0.0, -1.0))
            .world_transform(ORIGIN)
            .unwrap();
        let outer = insert(v(10.0, 0.0, 0.0), 0.0, v(0.0, 0.0, -1.0))
            .world_transform(ORIGIN)
            .unwrap();
        let world = inner.then(&outer);
        assert!(world.determinant() > 0.0);
        // Inner: (2, 0) -> OCS (3, 0) -> (-3, 0) in the outer block; outer:
        // -> OCS (7, 0) -> world (-7, 0).
        assert!(close(world.apply(p(2.0, 0.0)), p(-7.0, 0.0)));
    }

    #[test]
    fn per_axis_scale_and_mirroring_are_not_similarities() {
        let stretched = Affine2::placement(p(0.0, 0.0), 2.0, 1.0, 0.3);
        assert_eq!(stretched.similarity_scale(), None);
        let mirrored = Affine2::placement(p(0.0, 0.0), -1.0, 1.0, 0.0);
        assert_eq!(mirrored.similarity_scale(), None);
        assert!(mirrored.determinant() < 0.0);
        let flat = Affine2::placement(p(0.0, 0.0), 0.0, 1.0, 0.0);
        assert_eq!(flat.similarity_scale(), None);
    }

    fn insert_at(point: Point2D, rotation: f64, extrusion: crate::model::Point3D) -> InsertEntity {
        use crate::model::{Confidence, EntityCommon, EntityId, Origin, Point3D, Ref};
        InsertEntity {
            common: EntityCommon {
                id: EntityId::new(1),
                origin: Origin::Vector,
                confidence: Confidence::High,
                source_handle: Ref::Absent,
                layer: Ref::Absent,
                color_index: 256,
                true_color: None,
                invisible: false,
                linetype: crate::model::EntityLinetype::ByLayer,
                linetype_scale: 1.0,
                lineweight: Some(-1),
                transparency: Some(0),
            },
            block_name: Ref::Resolved("B".to_string()),
            insertion_point: Point3D {
                x: point.x,
                y: point.y,
                z: 0.0,
            },
            scale: Point3D {
                x: 1.0,
                y: 1.0,
                z: 1.0,
            },
            rotation,
            attribs: Vec::new(),
            extrusion,
            array: None,
            clip: None,
        }
    }

    fn z(z: f64) -> crate::model::Point3D {
        crate::model::Point3D { x: 0.0, y: 0.0, z }
    }

    #[test]
    fn a_mirror_copys_placement_reverses_the_world_x() {
        // Written at (-200, 50) in a system whose x is the world's -x, turned
        // 30 degrees there: the block's (10, 0) is 10 along that turn from
        // the insertion point, and the world sees both reversed in x.
        let insert = insert_at(p(-200.0, 50.0), 30f64.to_radians(), z(-1.0));
        let t = insert.world_transform(ORIGIN).expect("a flat plane");
        let q = t.apply(p(10.0, 0.0));
        let (sin, cos) = 30f64.to_radians().sin_cos();
        assert!((q.x - (200.0 - 10.0 * cos)).abs() < 1e-9, "{q:?}");
        assert!((q.y - (50.0 + 10.0 * sin)).abs() < 1e-9, "{q:?}");
        assert!(t.determinant() < 0.0);
        // In its own plane it is the plain placement.
        assert_eq!(insert.transform(ORIGIN).apply(p(0.0, 0.0)), p(-200.0, 50.0));
    }

    #[test]
    fn the_world_plane_places_as_before_and_a_tilted_one_not_at_all() {
        let insert = insert_at(p(3.0, 4.0), 0.5, z(1.0));
        assert_eq!(
            insert.world_transform(ORIGIN),
            Some(insert.transform(ORIGIN))
        );
        let tilted = insert_at(
            p(3.0, 4.0),
            0.5,
            crate::model::Point3D {
                x: 0.0,
                y: -0.6,
                z: 0.8,
            },
        );
        assert_eq!(tilted.world_transform(ORIGIN), None);
        assert_eq!(
            insert_at(p(0.0, 0.0), 0.0, z(0.0)).world_transform(ORIGIN),
            None
        );
    }

    /// A block whose base point is not the origin, placed as a drawing
    /// program's script built it: `line 6,1 7,2`, then `block BLOCK1 6,1`
    /// around that line, then `insert BLOCK1 6,1 0.5 0.5 30`. The line keeps
    /// its coordinates in the definition; the base point (6, 1) -- where the
    /// line starts -- lands on the insertion point, so the placed line starts
    /// there whatever the scale and rotation, and runs half as long, turned
    /// 30 degrees.
    #[test]
    fn a_block_reference_puts_the_base_point_on_the_insertion_point() {
        let mut i = insert(v(6.0, 1.0, 0.0), 30f64.to_radians(), v(0.0, 0.0, 1.0));
        i.scale = v(0.5, 0.5, 1.0);
        let base = v(6.0, 1.0, 0.0);
        let t = i.world_transform(base).expect("a flat plane");
        let start = t.apply(p(6.0, 1.0));
        assert!(
            (start.x - 6.0).abs() < 1e-12 && (start.y - 1.0).abs() < 1e-12,
            "{start:?}"
        );
        let end = t.apply(p(7.0, 2.0));
        let (dx, dy) = (end.x - 6.0, end.y - 1.0);
        assert!((dx.hypot(dy) - 0.5 * 2f64.sqrt()).abs() < 1e-12);
        assert!((dy.atan2(dx) - 75f64.to_radians()).abs() < 1e-12);
        // A base point at the origin changes nothing.
        assert_eq!(i.world_transform(ORIGIN), Some(i.transform(ORIGIN)));
    }

    fn grid(
        columns: u32,
        rows: u32,
        column_spacing: f64,
        row_spacing: f64,
    ) -> crate::model::InsertArray {
        crate::model::InsertArray {
            columns,
            rows,
            column_spacing,
            row_spacing,
        }
    }

    /// The grid turns with the reference and does not stretch with it: a
    /// 2 x 2 grid at 10 and 20 spacing, the reference turned a quarter and
    /// scaled by 3, puts the cell at column 1, row 0 ten units along the
    /// turned x axis -- not thirty.
    #[test]
    fn a_grid_cell_is_moved_by_the_turned_and_unscaled_spacing() {
        let mut i = insert(v(100.0, 50.0, 0.0), FRAC_PI_2, v(0.0, 0.0, 1.0));
        i.scale = v(3.0, 3.0, 1.0);
        i.array = Some(grid(2, 2, 10.0, 20.0));
        let own = i.world_transform(ORIGIN).unwrap();
        // Cell (0, 0) is the reference's own placement.
        assert_eq!(i.world_transform_at(ORIGIN, 0, 0), Some(own));
        // The block's origin lands on the insertion point, moved by the cell.
        let c1 = i
            .world_transform_at(ORIGIN, 1, 0)
            .unwrap()
            .apply(p(0.0, 0.0));
        assert!(close(c1, p(100.0, 60.0)), "{c1:?}");
        let r1 = i
            .world_transform_at(ORIGIN, 0, 1)
            .unwrap()
            .apply(p(0.0, 0.0));
        assert!(close(r1, p(80.0, 50.0)), "{r1:?}");
        // The linear part is the reference's own: only the offset moves.
        let moved = i.world_transform_at(ORIGIN, 1, 1).unwrap();
        assert_eq!(
            (moved.a, moved.b, moved.c, moved.d),
            (own.a, own.b, own.c, own.d)
        );
    }

    #[test]
    fn a_cell_offset_is_the_spacing_turned_and_zero_without_a_grid() {
        let mut i = insert(v(100.0, 50.0, 0.0), FRAC_PI_2, v(0.0, 0.0, 1.0));
        assert_eq!(i.cell_offset(2, 3), p(0.0, 0.0));
        i.scale = v(3.0, 3.0, 1.0);
        i.array = Some(grid(3, 4, 10.0, 20.0));
        assert!(close(i.cell_offset(1, 0), p(0.0, 10.0)));
        assert!(close(i.cell_offset(0, 1), p(-20.0, 0.0)));
    }

    #[test]
    fn a_reference_lists_the_placements_it_makes() {
        let mut i = insert(v(0.0, 0.0, 0.0), 0.0, v(0.0, 0.0, 1.0));
        assert_eq!(i.cells().collect::<Vec<_>>(), [(0, 0)]);
        i.array = Some(grid(2, 2, 1.0, 1.0));
        assert_eq!(
            i.cells().collect::<Vec<_>>(),
            [(0, 0), (1, 0), (0, 1), (1, 1)]
        );
        i.array = Some(grid(0, 2, 1.0, 1.0));
        assert_eq!(i.cells().count(), 0);
    }

    #[test]
    fn a_reference_without_a_grid_has_one_placement_whatever_the_cell() {
        let i = insert(v(5.0, 5.0, 0.0), 0.3, v(0.0, 0.0, 1.0));
        assert_eq!(
            i.world_transform_at(ORIGIN, 3, 4),
            i.world_transform(ORIGIN)
        );
    }

    #[test]
    fn a_grid_in_a_mirrored_plane_is_mirrored_with_it() {
        let mut i = insert(v(0.0, 0.0, 0.0), 0.0, v(0.0, 0.0, -1.0));
        i.array = Some(grid(2, 1, 10.0, 0.0));
        let c1 = i
            .world_transform_at(ORIGIN, 1, 0)
            .unwrap()
            .apply(p(0.0, 0.0));
        assert!(close(c1, p(-10.0, 0.0)), "{c1:?}");
    }

    #[test]
    fn cells_run_row_by_row_and_cells_on_one_spot_are_one_placement() {
        let cells: Vec<_> = grid(3, 2, 1.0, 1.0).cells().collect();
        assert_eq!(cells, [(0, 0), (1, 0), (2, 0), (0, 1), (1, 1), (2, 1)]);
        // A spacing of zero puts every cell of that direction on one spot.
        assert_eq!(
            grid(3, 2, 0.0, 1.0).cells().collect::<Vec<_>>(),
            [(0, 0), (0, 1)]
        );
        assert_eq!(
            grid(3, 2, 1.0, 0.0).cells().collect::<Vec<_>>(),
            [(0, 0), (1, 0), (2, 0)]
        );
        assert_eq!(grid(3, 2, 0.0, 0.0).cells().collect::<Vec<_>>(), [(0, 0)]);
        // No cell at all is not a grid a reader should write.
        assert_eq!(grid(0, 2, 1.0, 1.0).cells().count(), 0);
    }
}
