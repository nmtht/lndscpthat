"""Independent P6 numerical references; input source bytes, no evaluator output as truth."""
from dataclasses import dataclass
import hashlib, math
import numpy as np
from shapely.geometry import Point, Polygon, box
from shapely.strtree import STRtree

@dataclass(frozen=True)
class IES:
    vertical: np.ndarray
    horizontal: np.ndarray
    candela: np.ndarray
    multiplier: float
    lumens: float
    ballast: float
    future: float
    dimensions_m: tuple
    digest: str
    def sample(self,horizontal,vertical):
        if not np.isfinite([horizontal,vertical]).all() or not self.vertical[0]<=vertical<=self.vertical[-1]:return None
        theta=horizontal%360.;extent=self.horizontal[-1]
        if extent==0:theta=0.
        elif extent==90:theta=90-abs(90-(theta%180))
        elif extent==180:theta=180-abs(180-theta)
        values=[np.interp(vertical,self.vertical,row) for row in self.candela]
        return float(np.interp(theta,self.horizontal,values)*self.multiplier)
    def flux_lm(self):
        """Exact sin-weight integral of affine vertical intervals; declared coverage only."""
        theta=np.deg2rad(self.vertical);a,b=theta[:-1],theta[1:];v0,v1=self.candela[:,:-1],self.candela[:,1:];slope=(v1-v0)/(b-a)
        integ=(v0*(np.cos(a)-np.cos(b))+slope*(-(b-a)*np.cos(b)+np.sin(b)-np.sin(a))).sum(axis=1)
        if len(self.horizontal)==1:result=integ[0]*2*math.pi
        else:
            phi=np.deg2rad(self.horizontal);result=float(np.sum(np.diff(phi)*(integ[:-1]+integ[1:])/2)*360/self.horizontal[-1])
        return float(result*self.multiplier)

def parse_ies(raw):
    assert len(raw)<=512*1024;lines=raw.decode('ascii').splitlines();assert lines[0] in ('IESNA:LM-63-1995','IESNA:LM-63-2002','IES:LM-63-2019')
    k=next(i for i,line in enumerate(lines) if line.startswith('TILT='));assert lines[k]=='TILT=NONE'
    xs=np.asarray([float(t) for line in lines[k+1:] for t in line.replace(',',' ').split()]);assert len(xs)>=13 and np.isfinite(xs).all()
    lamps,lumens,m,nv,nh,kind,units,*tail=xs[:13];assert lamps==int(lamps) and 1<=lamps<=1000 and (lumens==-1 or lumens>=0)
    assert m>0 and kind==1 and units in (1,2) and nv==int(nv) and nh==int(nh) and 2<=nv<=361 and 1<=nh<=721
    nv,nh=int(nv),int(nh);assert len(xs)==13+nv+nh+nv*nh;v=xs[13:13+nv];h=xs[13+nv:13+nv+nh];c=xs[13+nv+nh:].reshape((nh,nv))
    assert v[0] in (0,90) and v[-1] in (90,180) and np.all(np.diff(v)>0)
    assert h[0]==0 and h[-1] in (0,90,180,360) and np.all(np.diff(h)>0)
    assert c.min()>=0 and (h[-1]!=360 or np.allclose(c[0],c[-1],rtol=1e-5,atol=1e-6))
    dims=np.array(tail[:3]);ballast,future,watts=tail[3:];assert np.all(dims>=0) and ballast>0 and future>=0 and watts>=0
    return IES(v,h,c,m,lumens,ballast,future,tuple(dims*(.3048 if units==1 else 1)),hashlib.sha256(raw).hexdigest())

def photometric_basis(yaw_deg,pitch_deg,roll_deg):
    y,p,r=np.deg2rad([yaw_deg,-pitch_deg,roll_deg]);cy,sy=math.cos(y),math.sin(y);cp,sp=math.cos(p),math.sin(p);cr,sr=math.cos(r),math.sin(r)
    rz=np.array([[cy,-sy,0],[sy,cy,0],[0,0,1.]])
    ry=np.array([[cp,0,sp],[0,1,0],[-sp,0,cp]])
    rx=np.array([[1.,0,0],[0,cr,-sr],[0,sr,cr]])
    return rz@ry@rx@np.diag([1.,1.,-1.])

def point_direct(profile,emission_xyz,receiver_xyz,normal_xyz,basis_world_from_ies,dimmer=1.,minimum_distance_m=0.):
    src=np.asarray(emission_xyz,float);p=np.asarray(receiver_xyz,float);n=np.asarray(normal_xyz,float);R=np.asarray(basis_world_from_ies,float)
    assert R.shape==(3,3) and np.max(np.abs(R.T@R-np.eye(3)))<1e-7 and np.isfinite(np.r_[src,p,n]).all() and np.linalg.norm(n)>0 and 0<=dimmer<=1
    if profile.lumens!=-1 or profile.ballast!=1 or profile.future!=1:return None
    q=p-src;r=np.linalg.norm(q)
    if r<=0 or r<minimum_distance_m:return None
    local=R.T@(q/r);theta=math.degrees(math.acos(float(np.clip(local[2],-1,1))));phi=math.degrees(math.atan2(local[1],local[0]))%360;I=profile.sample(phi,theta)
    if I is None:return None
    incidence=max(0.,float(np.dot(n/np.linalg.norm(n),-q/r)))
    return {'lux':I*dimmer*incidence/(r*r),'candela':I,'distance_m':float(r),'horizontal_deg':phi,'vertical_deg':theta,'incidence':incidence}

def terrain_ray_intersection(source,receiver,triangles,endpoint_epsilon_m=1e-6):
    """3D signed ray/plane hit + independent least-squares barycentric coverage.
    Strict interior hits only; endpoint/coplanar grazing not a strict crossing."""
    a,b=np.asarray(source,float),np.asarray(receiver,float);d=b-a;length=np.linalg.norm(d)
    if length<=2*endpoint_epsilon_m:return None
    earliest=None
    for t in np.asarray(triangles,float):
        n=np.cross(t[1]-t[0],t[2]-t[0]);norm=np.linalg.norm(n)
        if norm==0:continue
        denom=float(n@d)
        if abs(denom)<1e-12*norm*length:continue
        u=float(n@(t[0]-a)/denom)
        if not endpoint_epsilon_m/length < u < 1-endpoint_epsilon_m/length:continue
        q=a+u*d;M=np.stack([t[1]-t[0],t[2]-t[0]],axis=1);uv=np.linalg.lstsq(M,q-t[0],rcond=None)[0]
        if np.min(uv)>=-1e-9 and uv.sum()<=1+1e-9 and (earliest is None or u*length<earliest):earliest=float(u*length)
    return earliest

def polygon(region):
    xy=lambda p:(p['x'],p['y']) if isinstance(p,dict) else tuple(p)
    return Polygon([xy(p) for p in region['outer']],[[xy(p) for p in h] for h in region.get('holes',[])])

def circle_inside(domain,center,radius,clearance=0.,tolerance=1e-7):
    p=Point(center);return domain.covers(p) and p.distance(domain.boundary)+tolerance>=radius+clearance

def footprints_no_overlap(rows,tolerance=1e-7):
    bounds=[box(x-r,y-r,x+r,y+r) for x,y,r in rows];idx=STRtree(bounds);conflicts=[]
    for i,(x,y,r) in enumerate(rows):
        for j in idx.query(bounds[i]):
            if j<=i:continue
            xx,yy,rr=rows[j]
            if math.hypot(x-xx,y-yy)+tolerance<r+rr:conflicts.append((i,int(j)))
    return conflicts
