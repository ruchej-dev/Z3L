#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""K3-Mebel 7.x (observed 7.6.1289): geometry -> OBJ + JSON.
No Blender runtime needed. Requires Python 3.10+, numpy, shapely>=2.1.
Strict validation; no hardcoded filenames, groups or placement offsets.
Unknown scene classes, materials and parameters are not interpreted.
"""
from __future__ import annotations
import argparse, base64, collections, hashlib, json, math, struct, sys
from pathlib import Path
import numpy as np
try:
    from mathutils import Vector
    from mathutils.geometry import tessellate_polygon
except Exception:
    Vector = None
    tessellate_polygon = None
try:
    import shapely
    from shapely.geometry import Polygon
except Exception:
    shapely = None
    Polygon = None

class K3Error(ValueError):
    pass

def require(ok, message):
    if not ok:
        raise K3Error(message)

def unpack(d, fmt, p, end=None):
    n = struct.calcsize(fmt)
    if end is None: end = len(d)
    require(0 <= p <= end and n <= end-p, f'out of bounds: {fmt} at {p}')
    return struct.unpack_from(fmt, d, p)

def parse_container(d):
    require(len(d)>=10 and d[:7]==b'\xca3Scene', 'not K3: invalid signature')
    version, n = d[8:10]; p=10
    require(p+n<=len(d), 'truncated title')
    title=d[p:p+n].split(b'\0')[0].decode('cp1251','replace'); p+=n
    fields=[]; table=None; terminated=False
    while p<len(d):
        tag=d[p]
        if tag==0:
            p+=1;terminated=True;break
        require(p+2<=len(d),'truncated TLV header')
        tag,n=d[p:p+2]; p+=2
        require(p+n<=len(d),'truncated header TLV')
        value=d[p:p+n];p+=n
        fields.append({'tag':tag,'length':n,'hex':value.hex()})
        if tag==4 and n==80: table=value
    require(terminated and table is not None, 'section table missing')
    sections=[unpack(table,'<II',16+8*i) for i in range(8)]
    for i,(off,size) in enumerate(sections):
        require(off<=len(d) and size<=len(d)-off,f'section {i} outside file')
        require(not size or off>=p,f'section {i} overlaps header')
    intervals=sorted((o,o+n,i) for i,(o,n) in enumerate(sections) if n)
    for a,b in zip(intervals,intervals[1:]): require(a[1]<=b[0], 'overlapping sections')
    o,n=sections[2]; world=unpack(d,'<6d',o,o+n) if n>=48 else None
    if world is not None: require(all(math.isfinite(x) for x in world) and all(world[i]<=world[i+3] for i in range(3)), 'invalid scene bbox')
    return {'version_byte':version,'title':title,'header_end':p,'heap':unpack(table,'<I',12)[0], 'sections':[{'index':i,'offset':o,'size':n} for i,(o,n) in enumerate(sections)],'header_tlv':fields,'world_bbox_mm':world}

def topology(m):
    """Return faces as ordered contour vertex lists; validate all local sides."""
    ne,nf,nc=m['ne'],m['nf'],m['nc']; er=m['edge_records']; e=m['edges']; cr=m['contour_records']
    used_c=set(); used_s=set(); faces=[]; seams=[]; boundary=[]
    for i,(fp,np_,fm,nm) in enumerate(er,1):
        for sign,owner,nxt in ((1,fp,np_),(-1,fm,nm)):
            if owner>0:
                require(owner<=nf and 1<=abs(nxt)<=ne,'bad local edge side')
            elif owner==0:
                require(nxt==0,'zero owner with nonzero next')
                boundary.append(sign*i)
            else:
                tag=nxt&0xffff
                require(owner==-i and tag&0x8000 and tag&0x7fff,'unknown external side encoding')
                seams.append((sign*i,tag&0x7fff))
    expected={s*i for i,r in enumerate(er,1) for s,o in ((1,r[0]),(-1,r[2])) if o>0}
    for f,(ci,flags) in enumerate(m['face_records'],1):
        loops=[]; contour_ids=[]
        require(ci!=0,f'face {f} without contour')
        while ci:
            require(1<=ci<=nc and ci not in used_c,'invalid or shared contour')
            used_c.add(ci);contour_ids.append(ci)
            start,next_c=cr[ci-1];ref=start;vertices=[];first=None;prev=None;local=set()
            while True:
                require(1<=abs(ref)<=ne,'invalid signed edge reference')
                if ref in local:
                    require(ref==start and prev==first and len(vertices)>=3,'nonclosing/short contour');break
                require(ref not in used_s,'local edge side reused')
                i=abs(ref)-1; fp,np_,fm,nm=er[i];v0,v1,_=e[i]
                owner,nxt,a,b=(fp,np_,v0,v1) if ref>0 else (fm,nm,v1,v0)
                require(owner==f,'edge side belongs to different face')
                require(prev is None or prev==a,'vertex discontinuity')
                if first is None:first=a
                vertices.append(a);prev=b;local.add(ref);used_s.add(ref);ref=nxt
            loops.append(vertices);ci=next_c
        faces.append({'flags':flags,'contours':contour_ids,'loops':loops})
    require(used_c==set(range(1,nc+1)),'unused contours')
    require(used_s==expected,'unused local edge sides')
    return faces,seams,boundary

def read_mesh(d,p,end,limit):
    nv,ne,nf,nc,flags=unpack(d,'<5H',p,end)
    require(flags&0x8000 and flags&0x7fff and d[p+10:p+14]==b'\0'*4,'not a mesh header')
    require(3<=nv<=limit and 3<=ne<=limit and 1<=nf<=nc<=limit,'unsupported mesh counts')
    vo=p+14;eo=vo+24*nv;fb=eo+6*ne;fr=fb+8*ne;cr=fr+4*nf;ex=cr+4*nc;known_end=ex+4*ne
    require(known_end<=end,'mesh exceeds section')
    v=np.frombuffer(d,dtype='<f8',count=nv*3,offset=vo).reshape(nv,3).copy()
    require(np.isfinite(v).all() and (np.abs(v)<1e10).all(),'invalid vertices')
    edges=[]
    for a,b,fl in struct.iter_unpack('<3H',d[eo:fb]):
        require(1<=a<=nv and 1<=b<=nv and a!=b,'invalid edge endpoints');edges.append((a-1,b-1,fl))
    m=dict(offset=p,known_end=known_end,nv=nv,ne=ne,nf=nf,nc=nc,mesh_id=flags&0x7fff,raw_flags=flags,verts=v,edges=edges,edge_records=list(struct.iter_unpack('<4h',d[fb:fr])),face_records=list(struct.iter_unpack('<2h',d[fr:cr])),contour_records=list(struct.iter_unpack('<2h',d[cr:ex])),edge_extra=list(x[0] for x in struct.iter_unpack('<f',d[ex:known_end])),offsets={'vertices':vo,'edges':eo,'edge_topology':fb,'faces':fr,'contours':cr,'edge_extra':ex})
    # All 462 real mesh records in the three fixtures have this tail grammar.
    tail_type=unpack(d,'<H',known_end,end)[0]
    require(tail_type in (0,1,2),f'unsupported mesh tail type {tail_type}')
    tail_size=4 if tail_type==0 else 12+20*nv
    record_end=known_end+tail_size
    require(record_end<=end,'mesh tail outside section')
    require(d[record_end-2:record_end]==b'\0\0','unexpected mesh tail terminator')
    m.update(tail_type=tail_type,tail_size=tail_size,record_end=record_end)
    m['faces'],m['seams'],m['open_sides']=topology(m)
    return m

def scan_meshes(d,start,end,limit):
    """Locate polygon records, then partition() validates exact sequential boundaries."""
    meshes=[]; p=start; rejected=[]; zero_face_candidates=[]
    while p+14<=end:
        if d[p+9]&0x80 and d[p+10:p+14]==b'\0'*4:
            nv,ne,nf,nc,fl=struct.unpack_from('<5H',d,p)
            if 1<=nv<=limit and ne<=limit and nf<=nc<=limit:
                if nf==0 and nc==0 and ne==0 and nv<=2:
                    if len(zero_face_candidates)<10000:zero_face_candidates.append(p)
                if nv>=3 and ne>=3 and nf>=1:
                    try:m=read_mesh(d,p,end,limit)
                    except K3Error as err:
                        if len(rejected)<10000:rejected.append({'offset':p,'reason':str(err)})
                    else:
                        meshes.append(m);p=m['record_end'];continue
        p+=1
    require(meshes,'no supported polygon mesh records')
    return meshes,rejected,zero_face_candidates

def bbox(v):return np.r_[v.min(axis=0),v.max(axis=0)]

def partition(d,meshes,section_start):
    i=0;bodies=[]
    require(meshes[0]['offset']-10>=section_start,'body pool header outside section')
    total=unpack(d,'<I',meshes[0]['offset']-10)[0]
    require(1<=total<=len(meshes),'unsupported geometry pool count')
    require(d[meshes[0]['offset']-6:meshes[0]['offset']-4]==b'\0\0','unsupported pool separator')
    while i<len(meshes):
        p=meshes[i]['offset'];require(p-4>=section_start,'body count outside section')
        count=unpack(d,'<I',p-4)[0]
        require(1<=count<=len(meshes)-i,f'invalid body mesh count at {p-4}: {count}')
        if i:
            prev=meshes[i-1]['record_end']
            require(p==prev+6 and d[prev:prev+2]==b'\0\0','unrecognized gap between geometry blocks')
        group=meshes[i:i+count];ids={m['mesh_id'] for m in group}
        for a,b in zip(group,group[1:]):
            require(a['record_end']==b['offset'],'unrecognized gap inside geometry block')
        require(len(ids)==count,'duplicate local mesh ID inside body')
        b=dict(index=len(bodies),first_mesh=i,mesh_count=count,meshes=group, bbox=bbox(np.concatenate([m['verts'] for m in group])),code=0x8000|(max(ids)+1))
        require(max(ids)<0x7fff,'local mesh ID overflow');bodies.append(b);i+=count
    require(len(bodies)==total,f'pool count mismatch: declared {total}, found {len(bodies)}')
    return bodies

def oriented_endpoints(m,ref):
    a,b,_=m['edges'][abs(ref)-1];return (a,b) if ref>0 else (b,a)

class UnionFind:
    def __init__(self,n):self.parent=list(range(n))
    def find(self,i):
        while self.parent[i]!=i:
            self.parent[i]=self.parent[self.parent[i]];i=self.parent[i]
        return i
    def union(self,a,b):
        a,b=self.find(a),self.find(b)
        if a!=b:self.parent[b]=a

def triangulate_shapely(m,face,tol):
    """Exact constrained Delaunay triangulation (package-compatible)."""
    loops=face['loops'];v=m['verts']; outer=v[loops[0]];origin=outer[0]
    normal=np.cross(outer-origin,np.roll(outer,-1,axis=0)-origin).sum(axis=0)
    length=np.linalg.norm(normal);require(length>1e-14,'degenerate face normal');normal/=length
    deltas=outer-origin;idx=int(np.argmax(np.linalg.norm(deltas,axis=1)));u=deltas[idx];u=u-normal*np.dot(u,normal);u/=np.linalg.norm(u);w=np.cross(normal,u)
    ids=list(dict.fromkeys(i for loop in loops for i in loop));rel=v[ids]-origin
    residual=float(np.max(np.abs(rel@normal)));require(residual<=tol,f'nonplanar face: {residual} mm')
    coords={i:tuple(x) for i,x in zip(ids,rel@np.stack([u,w]).T)}
    poly=Polygon([coords[i] for i in loops[0]],[[coords[i] for i in l] for l in loops[1:]])
    require(poly.is_valid and poly.area>0,'invalid outer/hole polygon')
    rev={xy:i for i,xy in coords.items()};require(len(rev)==len(coords),'coincident vertices in face')
    result=[];area=0.0
    for t in shapely.constrained_delaunay_triangles(poly).geoms:
        pts=list(t.exterior.coords)[:3]
        require(all(p in rev for p in pts),'triangulator introduced a new vertex')
        tri=[rev[p] for p in pts];a,b,c=v[tri]
        if np.dot(np.cross(b-a,c-a),normal)<0:tri.reverse()
        require(len(set(tri))==3,'degenerate triangle');result.append(tuple(tri));area+=t.area
    require(abs(area-poly.area)<=1e-8*max(1.0,poly.area),'triangulation area mismatch')
    boundary={tuple(sorted((a,b))) for loop in loops for a,b in zip(loop,loop[1:]+loop[:1])}
    edge_counts=collections.Counter(tuple(sorted((a,b))) for tri in result for a,b in zip(tri,tri[1:]+tri[:1]))
    require({e for e,n in edge_counts.items() if n==1}==boundary and all(n in (1,2) for n in edge_counts.values()),'triangulation does not preserve all original boundary edges')
    require(len(result)==sum(len(l) for l in loops)+2*(len(loops)-1)-2,'unexpected triangle count for polygon with holes')
    return result,residual

def triangulate(m,face,tol):
    """Triangulate a planar face with holes without adding vertices.

    Uses Blender's tessellator when running inside Blender.  The original
    K3 loops are kept as the boundary; no holes are filled and no new
    vertices are introduced.
    """
    if shapely is not None:
        return triangulate_shapely(m,face,tol)
    loops=face['loops']; v=m['verts']
    require(len(loops)>=1,'face without outer loop')
    outer=v[loops[0]]
    require(len(outer)>=3,'short outer loop')
    origin=outer[0]
    normal=np.cross(outer-origin,np.roll(outer,-1,axis=0)-origin).sum(axis=0)
    length=np.linalg.norm(normal); require(length>1e-14,'degenerate face normal')
    normal/=length
    ids=list(dict.fromkeys(i for loop in loops for i in loop))
    rel=v[ids]-origin
    residual=float(np.max(np.abs(rel@normal)))
    require(residual<=tol,f'nonplanar face: {residual} mm')
    if tessellate_polygon is None:
        raise K3Error('triangulator unavailable: run inside Blender or install shapely')
    # Blender's tessellator takes a list of loops and returns triangle
    # indices into the concatenated loop vertex list.
    polylines=[[Vector(v[i]) for i in loop] for loop in loops]
    flat=[i for loop in loops for i in loop]
    tris=tessellate_polygon(polylines)
    result=[]
    for tri in tris:
        if len(tri)!=3: continue
        tri_ids=[flat[int(i)] for i in tri]
        if len(set(tri_ids))!=3: continue
        a,b,c=v[tri_ids]
        if np.dot(np.cross(b-a,c-a),normal)<0:
            tri_ids=[tri_ids[0],tri_ids[2],tri_ids[1]]
        result.append(tuple(tri_ids))
    require(result,'tessellator returned no triangles')
    # Area check (cheap; catches wrong hole orientation / missed loops).
    def tri_area(t):
        a,b,c=v[t[0]],v[t[1]],v[t[2]]
        return 0.5*float(np.linalg.norm(np.cross(b-a,c-a)))
    area=sum(tri_area(t) for t in result)
    # Area of the planar polygon by the shoelace formula in its own basis.
    u=outer[1]-origin; u=u-normal*np.dot(u,normal)
    if np.linalg.norm(u)<1e-12: u=np.cross(normal,[1,0,0])
    u=u/np.linalg.norm(u); w=np.cross(normal,u)
    def poly_area(loop):
        q=[(np.dot(v[i]-origin,u),np.dot(v[i]-origin,w)) for i in loop]
        return 0.5*abs(sum(q[k][0]*q[(k+1)%len(q)][1]-q[(k+1)%len(q)][0]*q[k][1] for k in range(len(q))))
    expected=poly_area(loops[0])-sum(poly_area(h) for h in loops[1:])
    require(abs(area-expected)<=1e-6*max(1.0,expected),f'triangulation area mismatch {area} vs {expected}')
    return result,residual

def build_body(body,tol,allow_partial):
    ms=body['meshes'];by_id={m['mesh_id']:m for m in ms};starts={};pos=0
    for m in ms:starts[m['mesh_id']]=pos;pos+=m['nv']
    vertices=np.concatenate([m['verts'] for m in ms]); uf=UnionFind(len(vertices));issues=[];triangles=[];all_sides={};seam_pairs=set();max_planar=0.
    for m in ms:
        mid=m['mesh_id']
        for ref,target in m['seams']:all_sides[(mid,ref)]=target
        for f,face in enumerate(m['faces'],1):
            try:t,res=triangulate(m,face,tol)
            except K3Error as exc:
                issues.append({'mesh_id':mid,'face':f,'reason':str(exc)});continue
            triangles.extend(tuple(i+starts[mid] for i in tri) for tri in t);max_planar=max(max_planar,res)
    for (mid,ref),target in all_sides.items():
        m=by_id[mid];a,b=oriented_endpoints(m,ref);candidates=[]
        tm=by_id.get(target)
        if tm is not None:
            for rr,back in tm['seams']:
                if back!=mid:continue
                c,e=oriented_endpoints(tm,rr)
                if np.max(np.abs(m['verts'][a]-tm['verts'][e]))<=tol and np.max(np.abs(m['verts'][b]-tm['verts'][c]))<=tol:
                    candidates.append((rr,c,e))
        if len(candidates)!=1:
            issues.append({'mesh_id':mid,'side':ref,'neighbor_id':target,'reason':f'{len(candidates)} reciprocal seam matches'});continue
        rr,c,e=candidates[0];pair=tuple(sorted(((mid,ref),(target,rr))))
        if pair not in seam_pairs:
            seam_pairs.add(pair);uf.union(starts[mid]+a,starts[target]+e);uf.union(starts[mid]+b,starts[target]+c)
    require(allow_partial or not issues,f'body {body["index"]}: {issues[:3]}')
    # Weld only explicit reciprocal seams, never coincident unrelated solids.
    lookup={};verts=[];remap=[]
    for i in range(len(vertices)):
        root=uf.find(i)
        if root not in lookup:lookup[root]=len(verts);verts.append(vertices[root])
        remap.append(lookup[root])
    ff=[tuple(remap[i] for i in t) for t in triangles];require(all(len(set(t))==3 for t in ff),'triangle collapsed after seam welding')
    counts=collections.Counter(tuple(sorted((a,b))) for t in ff for a,b in zip(t,t[1:]+t[:1]));directed=collections.Counter((a,b) for t in ff for a,b in zip(t,t[1:]+t[:1]))
    stats={'index':body['index'],'first_mesh':body['first_mesh'],'mesh_count':body['mesh_count'],'code':body['code'],'bbox_mm':body['bbox'].tolist(),'source_vertices':len(vertices),'vertices':len(verts),'triangles':len(ff),'seam_sides':len(all_sides),'seam_pairs':len(seam_pairs),'source_open_sides':sum(len(m['open_sides']) for m in ms),'boundary_edges':sum(n==1 for n in counts.values()),'nonmanifold_edges':sum(n>2 for n in counts.values()),'orientation_conflicts':sum(n==2 and directed[(a,b)]!=1 for (a,b),n in counts.items()),'max_planarity_error_mm':max_planar,'issues':issues}
    if stats['boundary_edges']!=stats['source_open_sides'] or stats['nonmanifold_edges'] or stats['orientation_conflicts']:
        stats['issues'].append({'reason':'exported mesh topology differs from source edge-side constraints'})
    require(allow_partial or not stats['issues'],f'body {body["index"]}: {stats["issues"][:3]}')
    return np.asarray(verts),ff,stats

def scan_instances(d,start,end,bodies,tol):
    accepted=[]; rejected=[]
    # A leaf record is 184 bytes from matrix start, excluding its unknown prefix/suffix.
    for p in range(start,end-184+1):
        tag=struct.unpack_from('<H',d,p+130)[0];idx=struct.unpack_from('<I',d,p+180)[0]
        if not tag&0x8000 or idx>=len(bodies):continue
        b=bodies[idx]
        if tag!=b['code']:continue
        values=struct.unpack_from('<6d',d,p+132)
        if not all(math.isfinite(x) for x in values) or not np.allclose(values,b['bbox'],atol=tol,rtol=0):continue
        matrix=np.array(struct.unpack_from('<16d',d,p)).reshape(4,4)
        if not np.isfinite(matrix).all() or not np.allclose(matrix[3],[0,0,0,1],atol=1e-8,rtol=0):continue
        rot=matrix[:3,:3];det=float(np.linalg.det(rot))
        if not np.allclose(rot@rot.T,np.eye(3),atol=1e-3,rtol=0) or abs(abs(det)-1)>1e-3:
            rejected.append({'offset':p,'body':idx,'reason':'unsupported non-rigid transform'});continue
        accepted.append({'offset':p,'body':idx,'code':tag,'unknown_128_hex':d[p+128:p+130].hex(),'local_bbox_mm':list(values),'matrix':matrix.tolist(),'determinant':det})
    return accepted,rejected

def node_headers(d,start,count,end):
    """Return an exact sequence of length-delimited node headers, or None."""
    if not 0<=count<=100000 or count>(end-start)//6:return None
    nodes=[];p=start
    for _ in range(count):
        if p+6>end:return None
        typ,n=struct.unpack_from('<HI',d,p)
        if not 1<=typ<=65535 or not 1<=n<=end-p-6:return None
        nodes.append((p,typ,n));p+=6+n
    return nodes if p==end else None

def rigid_matrix_at(d,p):
    m=np.array(struct.unpack_from('<16d',d,p)).reshape(4,4)
    if not np.isfinite(m).all() or not np.allclose(m[3],[0,0,0,1],atol=1e-8,rtol=0):return None
    r=m[:3,:3]
    if not np.allclose(r@r.T,np.eye(3),atol=1e-3,rtol=0) or abs(abs(float(np.linalg.det(r)))-1)>1e-3:return None
    return m

def parse_scene_tree(d,pool_end,end,instances):
    """Find root count + exact TLV tree. Cross-check all leaf placements.
    Type 7/14 matrices follow a variable prefix; earliest valid child stream
    is selected, and all candidate offsets are recorded for further research.
    """
    inst_by_offset={i['offset']:n for n,i in enumerate(instances)}
    def parse_node(head,depth):
        require(depth<128,'scene nesting limit exceeded')
        p,typ,n=head;start=p+6;stop=start+n
        info={'offset':p,'type':typ,'payload_size':n,'end':stop}
        if typ==6:
            mat=stop-184
            require(mat>=start and mat in inst_by_offset,'type-6 record does not match validated instance')
            info.update(kind='geometry_instance',instance_index=inst_by_offset[mat],body=instances[inst_by_offset[mat]]['body'],matrix_offset=mat,prefix_hex=d[start:mat].hex())
            return info,{mat}
        if typ==2 and n==73:
            vals=struct.unpack_from('<6d',d,stop-48)
            require(all(math.isfinite(x) for x in vals),'nonfinite line endpoints')
            info.update(kind='line',endpoints_mm=[list(vals[:3]),list(vals[3:])],prefix_hex=d[start:stop-48].hex())
            return info,set()
        if typ in (7,14):
            possible=[]
            # The last element of all observed 4x4 matrices is exactly 1.0.
            # Scan the bounded prefix for its byte pattern, not arbitrary 128-byte chunks.
            cursor=start+120;pattern=struct.pack('<d',1.)
            while cursor<=stop-60:
                match=d.find(pattern,cursor,stop-52)
                if match<0:break
                cursor=match+1;mpos=match-120
                if mpos<start or mpos+180>stop:continue
                count=struct.unpack_from('<I',d,mpos+176)[0]
                child_headers=node_headers(d,mpos+180,count,stop)
                if child_headers is None:continue
                box=struct.unpack_from('<6d',d,mpos+128)
                if not all(math.isfinite(x) for x in box) or any(box[i]>box[i+3] for i in range(3)):continue
                mat=rigid_matrix_at(d,mpos)
                if mat is None:continue
                possible.append((mpos,mat,box,child_headers))
            expected={x for x in inst_by_offset if start<=x<stop}
            for mpos,mat,box,child_headers in possible:
                try:
                    children=[];seen=set()
                    for h in child_headers:
                        child,ls=parse_node(h,depth+1)
                        require(not seen&ls,'duplicate leaf in group');seen.update(ls);children.append(child)
                    require(seen==expected,'group did not account for all leaf instances')
                except K3Error:continue
                info.update(kind='group' if typ==7 else 'panel_container',matrix_offset=mpos,matrix=mat.tolist(),bbox_raw_mm=list(box),prefix_hex=d[start:mpos].hex(),child_count=len(children),children=children,group_matrix_candidates=[x[0] for x in possible])
                return info,seen
            raise K3Error(f'no validated children stream for type {typ} node {p}')
        # The framing is retained even when the class is not understood.
        info.update(kind='unknown',payload_hex=d[start:stop].hex())
        return info,set()
    root_candidates=[]
    earliest=min(inst_by_offset)
    for q in range(pool_end,min(earliest,end-4)+1):
        count=struct.unpack_from('<I',d,q)[0]
        if not 1<=count<=100000:continue
        roots=node_headers(d,q+4,count,end)
        if roots is None or any(t not in (2,6,7,14) for _,t,_ in roots):continue
        try:
            nodes=[];seen=set()
            for h in roots:
                node,ls=parse_node(h,0);require(not seen&ls,'duplicate scene root leaves');seen.update(ls);nodes.append(node)
            require(seen==set(inst_by_offset),'root tree missing validated placements')
        except K3Error:continue
        root_candidates.append((q,nodes))
    require(root_candidates,'scene root stream not found')
    q,roots=root_candidates[0]
    # A nested group's child_count can also look like the root count when
    # its children reach the section end. Accept the outermost root only
    # if every later candidate is exactly a decoded child list.
    nested={}
    def child_streams(node):
        if 'children' in node:
            nested[node['matrix_offset']+176]=[c['offset'] for c in node['children']]
            for c in node['children']:child_streams(c)
    for node in roots:child_streams(node)
    def validate_group_candidates(node):
        children=node.get('children',[]);descendants=set()
        for c in children:descendants.update(validate_group_candidates(c))
        if 'group_matrix_candidates' in node:
            require(set(node['group_matrix_candidates'][1:])<=descendants,'ambiguous independent group matrices')
            descendants.add(node['matrix_offset'])
        return descendants
    for node in roots:validate_group_candidates(node)
    for later,ns in root_candidates[1:]:
        require(nested.get(later)==[n['offset'] for n in ns],'ambiguous independent scene root streams')
    lines=[];counts=collections.Counter();unknown=[]
    def annotate(node,path):
        counts[node['type']]+=1;node['path']=path
        if node['kind']=='geometry_instance':
            instances[node['instance_index']].update(node_offset=node['offset'],scene_path=path)
        elif node['kind']=='line':lines.append({'node_offset':node['offset'],'scene_path':path,'endpoints_mm':node['endpoints_mm']})
        elif node['kind']=='unknown':unknown.append(node['offset'])
        for i,child in enumerate(node.get('children',[])):annotate(child,path+[i])
    for i,node in enumerate(roots):annotate(node,[i])
    return {'root_count_offset':q,'nested_root_like_offsets':[x[0] for x in root_candidates[1:]],'root_count':len(roots),'end':end,'nodes':roots,'node_type_counts':dict(counts),'line_records':lines,'unknown_node_offsets':unknown,'pool_to_root_gap':{'offset':pool_end,'size':q-pool_end}}

def chunk_hints(d,start,end):
    """Heuristic ASCII/CP1251 name-description records, no attribute semantics."""
    out=[];p=start
    while p+2<end:
        n=d[p];q=p+1+n
        if 3<=n<=60 and q<end and d[q-1]==0 and all(32<=x<127 for x in d[p+1:q-1]):
            k=d[q];r=q+1+k
            if 1<=k<=200 and r<=end and d[r-1]==0:
                out.append({'offset':p,'data_offset':r,'name':d[p+1:q-1].decode('ascii'),'description':d[q+1:r-1].decode('cp1251','replace')});p=r;continue
        p+=1
    return out

def convert(src,out,units='mm',tol=1e-6,allow_partial=False,raw=False,limit=20000,dump_geometry=False,include_lines=False):
    d=src.read_bytes();header=parse_container(d);sec=header['sections'][6];start=sec['offset'];end=start+sec['size']
    meshes,rejected,zeros=scan_meshes(d,start,end,limit);bodies=partition(d,meshes,start)
    instances,bad_transforms=scan_instances(d,meshes[-1]['record_end'],end,bodies,tol)
    require(instances,'no validated scene instances; refusing to place geometry at origin')
    tree_error=None
    try:tree=parse_scene_tree(d,meshes[-1]['record_end'],end,instances)
    except K3Error as exc:
        if not allow_partial:raise
        tree=None;tree_error=str(exc)
    used={i['body'] for i in instances};orphans=sorted(set(range(len(bodies)))-used)
    require(allow_partial or not orphans,f'geometry blocks without placements: {orphans}')
    require(allow_partial or not bad_transforms,'unsupported transforms')
    body_geo=[build_body(b,tol,allow_partial) for b in bodies]
    scale=.001 if units=='m' else 1.;lines=['# K3 geometry export; units '+units,'# Source '+src.name];offset=1;world=[];instance_reports=[]
    for number,inst in enumerate(instances):
        vv,ff,stats=body_geo[inst['body']];matrix=np.array(inst['matrix']);wv=vv@matrix[:3,:3].T+matrix[:3,3];world.append(wv)
        name=f'instance_{number:03d}_body_{inst["body"]:03d}';lines.append('o '+name)
        lines.extend('v %.15g %.15g %.15g'%tuple(v*scale) for v in wv)
        reflected=inst['determinant']<0
        for a,b,c in ff:lines.append('f %d %d %d'%((a+offset,c+offset,b+offset) if reflected else (a+offset,b+offset,c+offset)))
        offset+=len(wv);instance_reports.append({**inst,'name':name,'world_bbox_mm':bbox(wv).tolist(),'vertices':len(wv),'triangles':len(ff),'boundary_edges':stats['boundary_edges'],'nonmanifold_edges':stats['nonmanifold_edges'],'orientation_conflicts':stats['orientation_conflicts']})
    surface_vertices=offset-1
    if include_lines and tree:
        for i,line in enumerate(tree['line_records']):
            lines.append(f'o guide_{i:03d}');lines.extend('v %.15g %.15g %.15g'%tuple(x*scale for x in v) for v in line['endpoints_mm']);lines.append(f'l {offset} {offset+1}');offset+=2
    actual=bbox(np.concatenate(world));expected=header['world_bbox_mm'];delta=float(np.max(np.abs(actual-np.asarray(expected)))) if expected is not None else None
    require(allow_partial or delta is None or delta<=tol,f'world bbox mismatch: {delta} mm')
    # Known arrays and leaf structures are documented by absolute offsets. Unknown byte gaps are retained as ranges.
    ranges=[(meshes[0]['offset']-10,meshes[-1]['record_end'])]+ ([(tree['root_count_offset'],end)] if tree else [(i['offset'],i['offset']+184) for i in instances]);ranges.sort();gaps=[];p=start
    for a,b in ranges:
        if p<a:gaps.append({'offset':p,'size':a-p})
        p=max(p,b)
    if p<end:gaps.append({'offset':p,'size':end-p})
    hints=chunk_hints(d,start,meshes[0]['offset'])
    meta={'source':src.name,'sha256':hashlib.sha256(d).hexdigest(),'file_size':len(d),'header':header,'units_obj':units,'tolerance_mm':tol,'status':'geometry_validated' if tree is not None and not tree['unknown_node_offsets'] and not orphans and not bad_transforms and (delta is None or delta<=tol) and not any(g[2]['issues'] for g in body_geo) else 'partial','limitations':['Polygon geometry, leaf placements, observed nested nodes and type-2 lines are decoded; original names, materials, UV semantics, parametric definitions and other object classes remain unknown.','Pool start, leaf placements and root stream are recovered by scanning and validated against sequential mesh boundaries and length-delimited scene nodes. Type-7/14 group matrix location uses the earliest valid bounded child stream; full prefix semantics are unknown.','No automatic filling of open surfaces. No visual or global self-intersection guarantee.'],'geometry_pool_offset':meshes[0]['offset']-10,'geometry_pool_end':meshes[-1]['record_end'],'counts':{'meshes':len(meshes),'faces':sum(m['nf'] for m in meshes),'contours':sum(m['nc'] for m in meshes),'bodies':len(bodies),'instances':len(instances),'source_triangles':sum(len(g[1]) for g in body_geo),'exported_vertices':surface_vertices,'obj_total_vertices':offset-1,'guide_lines':len(tree['line_records']) if tree else 0,'guide_lines_in_obj':len(tree['line_records']) if tree and include_lines else 0,'exported_triangles':sum(i['triangles'] for i in instance_reports),'seam_sides':sum(g[2]['seam_sides'] for g in body_geo),'seam_pairs':sum(g[2]['seam_pairs'] for g in body_geo)},'scene_tree':tree,'scene_tree_error':tree_error,'actual_world_bbox_mm':actual.tolist(),'world_bbox_max_error_mm':delta,'unplaced_bodies':orphans,'unsupported_transforms':bad_transforms,'bodies':[g[2] for g in body_geo],'instances':instance_reports,'meshes':[{'index':i,**{k:m[k] for k in ('offset','known_end','record_end','tail_type','tail_size','nv','ne','nf','nc','mesh_id','raw_flags','offsets')},'face_flag_counts':dict(collections.Counter(f['flags'] for f in m['faces']))} for i,m in enumerate(meshes)],'section6_unparsed_ranges':gaps,'note_on_ranges':'These are ranges outside recognized record framing. Tail and node prefix semantics within framed records are also not fully interpreted.','chunk_name_hints':hints,'rejected_mesh_candidates':rejected,'zero_face_header_candidates_not_interpreted':zeros}
    if dump_geometry:
        for record,m in zip(meta['meshes'],meshes):
            record.update(vertices_mm=m['verts'].tolist(),edges_zero_based=m['edges'],edge_topology=m['edge_records'],face_records=m['face_records'],contour_records=m['contour_records'],face_loops_zero_based=m['faces'],edge_extra=[x if math.isfinite(x) else None for x in m['edge_extra']],tail_hex=d[m['known_end']:m['record_end']].hex())
    if raw:meta['raw_sections_base64']=[base64.b64encode(d[s['offset']:s['offset']+s['size']]).decode('ascii') for s in header['sections']]
    out.parent.mkdir(parents=True,exist_ok=True);out.write_text('\n'.join(lines)+'\n',encoding='utf-8');report=out.with_suffix('.json');report.write_text(json.dumps(meta,indent=2,ensure_ascii=False,allow_nan=False),encoding='utf-8')
    print(f'{src}: {meta["status"]}, {meta["counts"]}, bbox error={delta} mm');print(f'OBJ: {out}\nJSON: {report}')
    return meta

def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('input',type=Path);p.add_argument('-o','--output',type=Path);p.add_argument('--units',choices=('mm','m'),default='mm');p.add_argument('--tolerance-mm',type=float,default=1e-6);p.add_argument('--allow-partial',action='store_true',help='allow reported incomplete faces, seams, orphan blocks or bbox mismatch; never invent placements');p.add_argument('--raw-sections',action='store_true',help='include all eight raw sections in JSON as Base64');p.add_argument('--mesh-limit',type=int,default=20000);p.add_argument('--dump-geometry',action='store_true',help='include raw topology arrays, vertices, contours and mesh tail bytes in JSON');p.add_argument('--include-lines',action='store_true',help='include auxiliary type-2 line records in OBJ; default is polygon geometry only');a=p.parse_args()
    if not math.isfinite(a.tolerance_mm) or a.tolerance_mm<=0:p.error('positive finite tolerance required')
    if not 3<=a.mesh_limit<=32767:p.error('mesh-limit must be 3..32767')
    out=a.output or a.input.with_name(a.input.stem+'_scene.obj')
    if out.suffix.lower()!='.obj':p.error('output must end in .obj')
    if a.input.resolve() in (out.resolve(),out.with_suffix('.json').resolve()):p.error('output would overwrite input')
    try:convert(a.input,out,a.units,a.tolerance_mm,a.allow_partial,a.raw_sections,a.mesh_limit,a.dump_geometry,a.include_lines)
    except (K3Error,OSError) as exc:print('ERROR:',exc,file=sys.stderr);return 1
    return 0
if __name__=='__main__':raise SystemExit(main())
