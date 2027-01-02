"""Analytic truth for independent P5 oracle (not actual product acceptance)."""
import unittest
from shapely.geometry import box,Polygon
from oracle import unit_grid,quantity_summary,partition_report,tin_overlay,oriented_footprint,compare_stations
class Analytic(unittest.TestCase):
    def test_simple_grid(self):
        D=box(0,0,2.5,2);p=unit_grid(D,1,1,0);q=quantity_summary(p,1)
        self.assertEqual((q['blank_count'],q['full_count'],q['cut_count']),(6,4,2));self.assertAlmostEqual(q['installed_m2'],5);self.assertAlmostEqual(q['theoretical_offcut_m2'],1);r=partition_report(D,[x for g in p.values() for x in g]);self.assertAlmostEqual(r['missing_m2'],0);self.assertAlmostEqual(r['overlap_m2'],0)
    def test_hole_disconnected_cut(self):
        D=Polygon([(0,0),(3,0),(3,3),(0,3)],holes=[[(1.2,.4),(1.8,.4),(1.8,2.6),(1.2,2.6)]]);p=unit_grid(D,1,1,0);q=quantity_summary(p,1);self.assertEqual(q['blank_count'],9);self.assertEqual(q['piece_count'],10);self.assertAlmostEqual(q['installed_m2'],D.area)
    def test_rotated(self):
        D=Polygon([(0,0),(8,0),(8,3),(4,3),(4,6),(0,6)],holes=[[(1,1),(2,1),(2,2),(1,2)]]);p=unit_grid(D,.5,.25,.01,angle_deg=37,anchor=(.3,-.7),pattern='run');r=partition_report(D,[x for g in p.values() for x in g]);self.assertLess(r['overlap_m2'],1e-8);self.assertLess(r['outside_m2'],1e-8);self.assertGreater(r['missing_m2'],0)
    def test_herringbone(self):
        D=box(-2,-2,2,2);p=unit_grid(D,1,2,0,pattern='herringbone');r=partition_report(D,[x for g in p.values() for x in g]);self.assertAlmostEqual(r['missing_m2'],0);self.assertAlmostEqual(r['overlap_m2'],0)
    def test_sign_retriangulate(self):
        old=[[(0,0,0),(2,0,0),(2,2,0)],[(0,0,0),(2,2,0),(0,2,0)]];new=[[(0,0,-1),(2,0,1),(0,2,-1)],[(2,0,1),(2,2,1),(0,2,-1)]];r=tin_overlay(old,new,box(0,0,2,2));self.assertAlmostEqual(r['cut_m3'],1);self.assertAlmostEqual(r['fill_m3'],1);self.assertAlmostEqual(r['max_grade_percent'],100);self.assertAlmostEqual(r['uncovered_m2'],0)
    def test_far_origin_and_hole(self):
        o=1e6;old=[[(o,o,0),(o+2,o,0),(o+2,o+2,0)],[(o,o,0),(o+2,o+2,0),(o,o+2,0)]];new=[[(p[0],p[1],.5) for p in t] for t in old];D=Polygon([(o,o),(o+2,o),(o+2,o+2),(o,o+2)],holes=[[(o+.5,o+.5),(o+1.5,o+.5),(o+1.5,o+1.5),(o+.5,o+1.5)]]);r=tin_overlay(old,new,D);self.assertAlmostEqual(r['fill_m3'],1.5);self.assertAlmostEqual(r['cut_m3'],0);self.assertAlmostEqual(r['covered_m2'],3)
    def test_missing_coverage(self):
        t=[[(0,0,0),(1,0,0),(0,1,0)]];r=tin_overlay(t,t,box(0,0,1,1));self.assertAlmostEqual(r['uncovered_m2'],.5);self.assertAlmostEqual(r['max_abs_delta_m'],0)
    def test_station(self):
        x=compare_stations([(0,0),(4,0),(4,5)],[1,4,6],1);self.assertEqual(x[0],([1.,1.],0));self.assertEqual(x[1],([3.,0.],90));self.assertEqual(x[2],([3.,2.],90));p=oriented_footprint((3,2),2,.5,30);self.assertAlmostEqual(p.area,1.);self.assertAlmostEqual(p.centroid.x,3.)
if __name__=='__main__':unittest.main()
