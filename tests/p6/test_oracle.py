from pathlib import Path
import math,unittest
import numpy as np
from shapely.geometry import Polygon
from oracle import parse_ies, point_direct, circle_inside, footprints_no_overlap, photometric_basis, terrain_ray_intersection
F=Path(__file__).parent/'fixtures'
class IndependentReferenceTests(unittest.TestCase):
    def test_isotropic_flux_and_distance(self):
        x=parse_ies((F/'absolute-isotropic.ies').read_bytes());self.assertAlmostEqual(x.flux_lm(),400*math.pi,10);basis=np.diag([1,1,-1])
        for d in (1,2,4,5):self.assertAlmostEqual(point_direct(x,[0,0,d],[0,0,0],[0,0,1],basis)['lux'],100/d**2,12)
        self.assertAlmostEqual(point_direct(x,[0,0,5],[0,0,0],[0,1,1],basis)['lux'],4/math.sqrt(2))
        self.assertEqual(point_direct(x,[0,0,5],[0,0,0],[0,0,-1],basis)['lux'],0)
        self.assertIsNone(point_direct(x,[0,0,.1],[0,0,0],[0,0,1],basis,minimum_distance_m=.2))
    def test_asymmetric_interpolation(self):
        x=parse_ies((F/'absolute-asym.ies').read_bytes());self.assertAlmostEqual(x.sample(45,45),80);self.assertEqual(x.sample(90,30),90);self.assertEqual(x.sample(-90,30),120);self.assertEqual(x.sample(360,30),160);self.assertEqual(x.sample(270,60),36)
        v=np.linspace(0,math.pi,100001);h=np.linspace(0,360,721);vals=np.array([np.interp(v,np.deg2rad(x.vertical),row) for row in x.candela]);rows=np.trapezoid(vals*np.sin(v),v,axis=1)*x.multiplier
        self.assertAlmostEqual(x.flux_lm(),float(np.trapezoid(np.interp(h,x.horizontal,rows),np.deg2rad(h))),5)
    def test_quadrant(self):
        x=parse_ies((F/'absolute-quadrant.ies').read_bytes())
        for h in (20,160,200,-20):self.assertEqual(x.sample(h,35),25)
        self.assertIsNone(x.sample(0,100));self.assertIsNone(x.sample(float('nan'),0))
    def test_bad_profile(self):
        raw=(F/'absolute-isotropic.ies').read_bytes()
        for bad in [raw.replace(b'TILT=NONE',b'TILT=INCLUDE'),raw.replace(b'0 30 90 180',b'0 30 30 180'),raw.replace(b'100 100 100 100',b'100 100 -1 100'),raw+b' 1']:
            with self.assertRaises(AssertionError):parse_ies(bad)
    def test_disk_constraints(self):
        r=Polygon([(0,0),(10,0),(10,10),(0,10)],holes=[[(4,4),(6,4),(6,6),(4,6)]])
        self.assertTrue(circle_inside(r,(2,2),1));self.assertFalse(circle_inside(r,(.5,2),1));self.assertFalse(circle_inside(r,(3.5,5),1));self.assertFalse(circle_inside(r,(5,5),.1));self.assertEqual(footprints_no_overlap([(0,0,1),(2,0,1),(3.5,0,.6)]),[(1,2)])
    def test_rotation_and_ray(self):
        x=parse_ies((F/'absolute-asym.ies').read_bytes());R=photometric_basis(90,0,0)
        np.testing.assert_allclose(R[:,0],[0,1,0],atol=1e-12);np.testing.assert_allclose(R[:,1],[-1,0,0],atol=1e-12);np.testing.assert_allclose(photometric_basis(0,90,0)[:,2],[1,0,0],atol=1e-12)
        src=np.array([0.,0,5]);q=src+4*(R[:,0]*math.sin(math.pi/6)+R[:,2]*math.cos(math.pi/6));out=point_direct(x,src,q,[0,0,1],R,dimmer=.5);self.assertAlmostEqual(out['lux'],160*.5*math.sqrt(3)/2/16)
        tris=[[[0,-1,0],[2,-1,2],[2,1,2]],[[0,-1,0],[2,1,2],[0,1,0]],[[2,-1,2],[4,-1,0],[4,1,0]],[[2,-1,2],[4,1,0],[2,1,2]]]
        self.assertAlmostEqual(terrain_ray_intersection([0,0,1],[4,0,1],tris),1.,9);self.assertIsNone(terrain_ray_intersection([0,0,4],[4,0,4],tris))
        self.assertIsNone(terrain_ray_intersection([.5,.5,3],[.5,.5,0],[[[0,0,0],[1,0,0],[1,1,0]],[[0,0,0],[1,1,0],[0,1,0]]]))
if __name__=='__main__':unittest.main()
