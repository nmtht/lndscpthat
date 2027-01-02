"""Unit tests for the independent checker itself; not project acceptance."""
import json
import unittest
from pathlib import Path
from shapely.geometry import Polygon
from check_geometry import audit_topology, audit_grade, multipoly, stable_json_digest
from fixtures import build

class IndependentCheckerTests(unittest.TestCase):
    def test_frozen_reference(self):
        actual=build()
        expected=json.loads((Path(__file__).parent/"reference.json").read_text())
        self.assertEqual(actual,expected)
        self.assertEqual(sum(len(actual["seeds"]) for _ in actual["cases"]),60)
        self.assertTrue(all(c["preparation_diagnostic"]["feasible_centerline_component_area_m2"]>0 for c in actual["cases"]))

    def native_fake_test_data(self):
        # Only tests checker sensitivity to IDs; no claim these are real outputs.
        return {"paths":[{"object_id":25,"native_segment_ids":[1]},{"object_id":26,"native_segment_ids":[2]}],"network":{
            "nodes":[{"id":10,"xy":[0,0],"incident":[1]},{"id":11,"xy":[5,5],"incident":[1,2]},{"id":12,"xy":[10,0],"incident":[2]}],
            "edges":[{"id":1,"a":10,"b":11,"source_object_id":25,"segment_id":1,"t0":0,"t1":1},
                     {"id":2,"a":11,"b":12,"source_object_id":26,"segment_id":2,"t0":0,"t1":1}]}}
    def test_native_id_connectivity_not_visual_touch(self):
        x=self.native_fake_test_data();a=[{"xy":[0,0]},{"xy":[10,0]}]
        self.assertEqual(audit_topology(x,a,{25,26})["reachable_entrances"],2)
        x["network"]["nodes"][1]["incident"]=[1]
        x["network"]["nodes"].append({"id":13,"xy":[5,5],"incident":[2]})
        x["network"]["edges"][1]["a"]=13
        with self.assertRaises(AssertionError):
            audit_topology(x,a,{25,26})
    def test_independent_grade_piecewise(self):
        from shapely.geometry import LineString
        # 10% x grade on first face, 20% on second; y constant.
        tin=[[[0,0,0],[5,0,.5],[5,5,.5]],[[0,0,0],[5,5,.5],[0,5,0]],
             [[5,0,.5],[10,0,1.5],[10,5,1.5]],[[5,0,.5],[10,5,1.5],[5,5,.5]]]
        out=audit_grade([LineString([[0,2],[10,2]])],tin)
        self.assertAlmostEqual(out["max_longitudinal_grade_percent"],20)
        self.assertAlmostEqual(out["covered_chord_m"],10)
        with self.assertRaises(AssertionError):
            audit_grade([LineString([[0,2],[12,2]])],tin)
    def test_polygon_hole_retained(self):
        g=multipoly({"regions":[{"outer":[[0,0],[10,0],[10,10],[0,10]],"holes":[[[3,3],[4,3],[4,4],[3,4]]]}]})
        self.assertAlmostEqual(g.area,99)
        self.assertAlmostEqual(g.intersection(Polygon([[3,3],[4,3],[4,4],[3,4]])).area,0)
    def test_diversity_rejects_same_geometry_recolor(self):
        from shapely.geometry import LineString
        from shapely.ops import unary_union
        from check_runs import diversity
        route=LineString([(0,0),(10,0)]).buffer(1)
        z1=[Polygon([(0,1),(5,1),(5,10),(0,10)]),Polygon([(5,1),(10,1),(10,10),(5,10)])]
        z2=[Polygon([(0,1),(10,1),(10,5),(0,5)]),Polygon([(0,5),(10,5),(10,10),(0,10)])]
        z3=[Polygon([(0,1),(10,1),(10,10),(0,10)])]
        def row(recipe,zones,edge):
            return {"seed":42,"recipe":recipe,"poly":route,"zone_parts":zones,
                    "zone_boundary_poly":edge}
        a=row("bioflow",z1,LineString([(5,1),(5,10)]).buffer(.25))
        same=row("green_rooms",z1,a["zone_boundary_poly"])
        c=row("radial",z3,Polygon())
        self.assertEqual(diversity(["X"],{"X":[a,same,c]})["X"]["status"],"FAIL")
        b=row("green_rooms",z2,LineString([(0,5),(10,5)]).buffer(.25))
        self.assertEqual(diversity(["X"],{"X":[a,b,c]})["X"]["status"],"PASS")
    def test_stable_digest(self):
        self.assertEqual(stable_json_digest({"x":1,"y":2}),stable_json_digest({"y":2,"x":1}))
        self.assertNotEqual(stable_json_digest({"x":1,"y":2}),stable_json_digest({"y":3,"x":1}))
if __name__=="__main__":
    unittest.main()
