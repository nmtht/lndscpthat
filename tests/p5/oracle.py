"""P5 independent GEOS/Numpy geometry oracle; no production engine imports."""
import math
import numpy as np
from shapely.geometry import Polygon, LineString, box
from shapely.affinity import rotate, translate
from shapely.ops import unary_union
from shapely.strtree import STRtree

ABS_AREA=1e-4

def polygons(g):
    if g.is_empty:return []
    if g.geom_type=='Polygon':return [g] if g.area>0 else []
    if g.geom_type in ('MultiPolygon','GeometryCollection'):return [p for x in g.geoms for p in polygons(x)]
    return []

def unit_grid(domain,w,l,gap,anchor=(0,0),angle_deg=0,pattern='stack',bond=.5,include_cells=False):
    """Independent exact infinite lattice, nominal blank width/length exclude gap.
    Herringbone actual modular lattice H(0,0)..(2,1), V(2,0)..(3,2), basis (2,2),(1,-1)."""
    if not domain.is_valid or domain.is_empty or min(w,l)<=0 or gap<0:raise ValueError('invalid domain or format')
    x,y=anchor; local=rotate(translate(domain,-x,-y),-angle_deg,origin=(0,0));a,b,c,d=local.bounds
    px=w+gap;py=l+gap;nom=[]
    if pattern=='herringbone':
        # w is short module, l long. Each pair contains two orthogonal blanks.
        if not math.isclose(py,2*px,rel_tol=1e-10,abs_tol=1e-10):raise ValueError('non-modular herringbone')
        # independent inverse lattice transform of expanded coordinate bbox
        basis=np.array([[2,1],[2,-1]],float)*px;inv=np.linalg.inv(basis)
        uv=np.array([inv@np.array([xx,yy]) for xx in (a-3*px,c+3*px) for yy in (b-3*px,d+3*px)])
        imin,jmin=np.floor(uv.min(axis=0)).astype(int);imax,jmax=np.ceil(uv.max(axis=0)).astype(int)
        for i in range(imin,imax+1):
            for j in range(jmin,jmax+1):
                X,Y=basis@np.array([i,j]);nom.extend([((i,j,0),box(X,Y,X+2*px,Y+px)),((i,j,1),box(X+2*px,Y,X+3*px,Y+2*px))])
    elif pattern in ('stack','run'):
        for row in range(math.floor(b/py)-1,math.ceil(d/py)+1):
            phase=(row&1)*bond*px if pattern=='run' else 0.
            for col in range(math.floor((a-phase)/px)-1,math.ceil((c-phase)/px)+1):
                X=col*px+phase;Y=row*py;nom.append(((row,col,0),box(X,Y,X+px,Y+py)))
    else:raise ValueError('unsupported pattern')
    if len(nom)>2_000_000:raise ValueError('QA enumeration budget exceeded')
    out={}
    for key,p in nom:
        cell=local.intersection(p)
        if cell.area<=0:continue
        x0,y0,x1,y1=p.bounds;blank=box(x0+gap/2,y0+gap/2,x1-gap/2,y1-gap/2)
        parts=polygons(cell.intersection(blank));world=lambda q:translate(rotate(q,angle_deg,origin=(0,0)),x,y)
        if include_cells:out[key]={'unit':[world(q) for q in parts],'joint':[world(q) for q in polygons(cell.difference(blank))]}
        elif parts:out[key]=[world(q) for q in parts]
    return out

def quantity_summary(pieces,nominal_area):
    """One touched nominal blank even when clipping splits disconnected pieces."""
    installed=sum(p.area for group in pieces.values() for p in group)
    full=sum(abs(sum(p.area for p in group)-nominal_area)<=max(1.,nominal_area)*1e-9 for group in pieces.values())
    blank=len(pieces)*nominal_area
    return dict(blank_count=len(pieces),full_count=full,cut_count=len(pieces)-full,piece_count=sum(map(len,pieces.values())),installed_m2=installed,blank_m2=blank,theoretical_offcut_m2=max(0.,blank-installed))

def partition_report(domain,units,joints=(),border=()):
    groups=[list(units),list(joints),list(border)];parts=[p for x in groups for p in x];U=unary_union(parts);g=[unary_union(x) for x in groups]
    return dict(domain_m2=domain.area,unit_m2=g[0].area,joint_m2=g[1].area,border_m2=g[2].area,union_m2=U.area,overlap_m2=sum(p.area for p in parts)-U.area,outside_m2=U.difference(domain).area,missing_m2=domain.difference(U).area,unit_border_overlap_m2=g[0].intersection(g[2]).area)

def _plane(vertices,origin):
    v=np.asarray(vertices,float);xy=v[:,:2]-np.asarray(origin,float)
    if v.shape!=(3,3) or not np.isfinite(v).all():raise ValueError('expected finite xyz triangle')
    ab=np.linalg.solve(xy[1:]-xy[0],v[1:,2]-v[0,2]);c=v[0,2]-ab@xy[0];p=Polygon(xy)
    if not p.is_valid or p.area<=0:raise ValueError('degenerate TIN')
    return p,np.r_[ab,c]

def _integral(g,d):
    return sum(p.area*(d@np.array([p.centroid.x,p.centroid.y,1.])) for p in polygons(g))

def _signed(g,d):
    a,b,c=d;norm=math.hypot(a,b)
    if g.is_empty:return 0.,0.
    if norm==0:return max(0.,g.area*c),max(0.,-g.area*c)
    x0,y0,x1,y1=g.bounds;vals=np.array([[x,y,1] for x in (x0,x1) for y in (y0,y1)])@d
    if vals.min()>=0:return max(0.,_integral(g,d)),0.
    if vals.max()<=0:return 0.,max(0.,-_integral(g,d))
    # Independent affine half-plane polygon around actual bounded shape retains holes.
    n=np.array([a,b])/norm;t=np.array([-n[1],n[0]]);center=np.array([(x0+x1)/2,(y0+y1)/2]);q=center-n*((a*center[0]+b*center[1]+c)/norm)
    k=4*(math.hypot(x1-x0,y1-y0)+math.dist(q,center)+1.)
    plus=Polygon([q-t*k,q+t*k,q+t*k+n*k,q-t*k+n*k]);minus=Polygon([q+t*k,q-t*k,q-t*k-n*k,q+t*k-n*k])
    return max(0.,_integral(g.intersection(plus),d)),max(0.,-_integral(g.intersection(minus),d))

def tin_overlay(original,proposed,domain,origin=None):
    """Exact signed affine integration on independent GEOS triangle overlay, no abs(z) cancellation."""
    if origin is None:origin=domain.bounds[:2]
    D=translate(domain,-origin[0],-origin[1]);old=[_plane(x,origin) for x in original];new=[_plane(x,origin) for x in proposed]
    if not old or not new:raise ValueError('missing TIN')
    U0=unary_union([p for p,_ in old]);U1=unary_union([p for p,_ in new]);covered=D.intersection(U0).intersection(U1)
    old_overlap=sum(p.intersection(D).area for p,_ in old)-U0.intersection(D).area;new_overlap=sum(p.intersection(D).area for p,_ in new)-U1.intersection(D).area
    tree=STRtree([p for p,_ in old]);fill=cut=area=grade=maxd=0.
    for p1,c1 in new:
        pd=p1.intersection(D)
        if pd.area<=0:continue
        for i in tree.query(pd,predicate='intersects'):
            p0,c0=old[int(i)];g=pd.intersection(p0)
            if g.area<=0:continue
            grade=max(grade,100*math.hypot(*c1[:2]))
            d=c1-c0;f,c=_signed(g,d);fill+=f;cut+=c;area+=g.area
            for part in polygons(g):
                pts=np.asarray(part.exterior.coords);maxd=max(maxd,float(np.max(np.abs(np.c_[pts,np.ones(len(pts))]@d))))
    return dict(domain_m2=D.area,covered_m2=covered.area,uncovered_m2=D.difference(covered).area,triangle_overlap_m2=max(0.,old_overlap,new_overlap),overlay_sum_m2=area,cut_m3=cut,fill_m3=fill,net_m3=fill-cut,max_grade_percent=grade,max_abs_delta_m=maxd)

def oriented_footprint(xy,width,depth,yaw_deg):
    if min(width,depth)<=0:raise ValueError('invalid asset dimensions')
    return translate(rotate(box(-width/2,-depth/2,width/2,depth/2),yaw_deg,origin=(0,0)),*xy)

def compare_stations(polyline,stations,offset=0.):
    """Independent GEOS arclength; exact corner policy adapter can override tangent."""
    xy=np.asarray(polyline,float);v=np.diff(xy,axis=0);d=np.linalg.norm(v,axis=1)
    if np.any(d<=0):raise ValueError('zero chord')
    cum=np.r_[0,np.cumsum(d)];line=LineString(xy);res=[]
    for s in stations:
        if s<0 or s>cum[-1]+1e-9:raise ValueError('station outside actual length')
        i=min(len(v)-1,max(0,int(np.searchsorted(cum,s,side='right')-1)));t=v[i]/d[i];p=np.array(line.interpolate(min(s,cum[-1])).coords[0])+offset*np.array([-t[1],t[0]])
        res.append((p.tolist(),math.degrees(math.atan2(t[1],t[0]))))
    return res
