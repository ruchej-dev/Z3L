#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Independent OBJ regression checks for the three supplied K3 fixtures.
Usage: python test_k3_export.py [fixtures_directory]
Requires k3_scene_export.py, numpy and shapely>=2.1.
"""
from __future__ import annotations
import argparse, collections, hashlib, math, tempfile
from pathlib import Path
import numpy as np
from k3_scene_export import convert, parse_container, K3Error

FIXTURES = {
    '215.k3': dict(sha='a76d5143eba04b36027e9b190bb18a80a35b4e6e0d45a61db828fab91778b3cb',
        meshes=2, faces=30, contours=32, bodies=1, instances=1, source_triangles=112,
        exported_vertices=56, exported_triangles=112, seam_sides=96, seam_pairs=48,
        guide_lines=0, boundary=0, closed=1, nodes={6:1}, bbox=[0,0,0,100,100,100],
        pool=(61160,68422),root=68434),
    'Накладная.k3': dict(sha='1d96f6d787b3a7f39060fccf0a7112646f62b1de56aae54933236fe21efef9c4',
        meshes=120, faces=727, contours=743, bodies=7, instances=8, source_triangles=2534,
        exported_vertices=1423, exported_triangles=2754, seam_sides=2386,seam_pairs=1193,
        guide_lines=3,boundary=88,closed=7,nodes={2:3,6:8,7:2},bbox=[-18.1,-56.6,-30.25,18.9,12.5,30.25],
        pool=(39716,167928),root=167940),
    '214.k3': dict(sha='cab4182b3b0cdc0d78a1d3c405c1c63bad2e1f17dfaef95157e6db07c29233d3',
        meshes=340, faces=2745, contours=2765, bodies=31, instances=55, source_triangles=6760,
        exported_vertices=12660,exported_triangles=24996,seam_sides=5896,seam_pairs=2948,
        guide_lines=32,boundary=176,closed=53,nodes={2:32,6:55,7:63,14:7},bbox=[230,450,1438,530,799,2158],
        pool=(80303,501739),root=507310),
}


def read_obj(path):
    # Independent consumer: read the actual emitted OBJ, not the exporter arrays.
    v=[];f=[];lines=[];objects={};cur=None
    for raw in path.read_text(encoding='utf-8').splitlines():
        tok=raw.split()
        if not tok or tok[0].startswith('#'):continue
        k=tok[0]
        if k=='o':
            cur=tok[1];assert cur not in objects;objects[cur]=dict(vertices=[],faces=[],lines=[])
        elif k=='v':
            assert cur is not None and len(tok)==4
            p=tuple(map(float,tok[1:]));assert all(math.isfinite(x) for x in p)
            objects[cur]['vertices'].append(len(v));v.append(p)
        elif k in ('f','l'):
            assert cur is not None and len(tok)==(4 if k=='f' else 3)
            idx=tuple(int(x)-1 for x in tok[1:]);assert all(0<=i<len(v) for i in idx)
            assert len(set(idx))==len(idx)
            objects[cur]['faces' if k=='f' else 'lines'].append(idx)
            (f if k=='f' else lines).append(idx)
        else:raise AssertionError(f'unexpected OBJ record {k}')
    for o in objects.values():
        own=set(o['vertices']);assert all(set(x)<=own for x in o['faces']+o['lines'])
    return np.asarray(v),np.asarray(f,dtype=int),lines,objects


def ray_hits(vertices,faces,x,z):
    """Intersections of a Y-parallel line with nondegenerate projected triangles."""
    hits=[]
    for t in faces:
        a,b,c=vertices[t];ab=b-a;ac=c-a
        m=np.array([[ab[0],ac[0]],[ab[2],ac[2]]])
        if abs(np.linalg.det(m))<1e-12:continue
        u,w=np.linalg.solve(m,[x-a[0],z-a[2]])
        if u>=-1e-10 and w>=-1e-10 and u+w<=1+1e-10:hits.append(a[1]+u*ab[1]+w*ac[1])
    return sorted(set(round(y,8) for y in hits))


def run(directory):
    with tempfile.TemporaryDirectory(prefix='k3-regression-') as tmp:
        for name,expected in FIXTURES.items():
            src=directory/name;out=Path(tmp)/(src.stem+'.obj')
            assert hashlib.sha256(src.read_bytes()).hexdigest()==expected['sha'],f'fixture changed: {name}'
            report=convert(src,out,include_lines=True)
            assert report['status']=='geometry_validated' and report['world_bbox_max_error_mm']<=1e-6
            assert not report['unplaced_bodies'] and not report['scene_tree']['unknown_node_offsets']
            assert report['scene_tree']['node_type_counts']==expected['nodes']
            assert report['scene_tree']['root_count_offset']==expected['root']
            assert (report['geometry_pool_offset'],report['geometry_pool_end'])==expected['pool']
            for k,val in report['counts'].items():
                if k in expected:assert val==expected[k],(name,k,val,expected[k])
            assert sum(i['boundary_edges']==0 for i in report['instances'])==expected['closed']
            v,f,l,objects=read_obj(out)
            assert len(v)==expected['exported_vertices']+2*expected['guide_lines']
            assert len(f)==expected['exported_triangles'] and len(l)==expected['guide_lines']
            assert len(objects)==expected['instances']+expected['guide_lines']
            used=np.unique(f);assert len(used)==expected['exported_vertices']
            surface=v[used];assert np.allclose(np.r_[surface.min(0),surface.max(0)],expected['bbox'],atol=1e-6,rtol=0)
            e=collections.Counter(tuple(sorted((a,b))) for tri in f for a,b in zip(tri,np.roll(tri,-1)))
            direct=collections.Counter((a,b) for tri in f for a,b in zip(tri,np.roll(tri,-1)))
            assert sum(n==1 for n in e.values())==expected['boundary']
            assert all(n<=2 for n in e.values())
            assert all(direct[a,b]==direct[b,a]==1 for (a,b),n in e.items() if n==2)
            for (a,b),line in zip(l,report['scene_tree']['line_records']):assert np.allclose(v[[a,b]],line['endpoints_mm'],atol=1e-6,rtol=0)
            if name=='215.k3':
                assert len(used)-len(e)+len(f)==0
                vol=float(np.einsum('ij,ij->i',v[f[:,0]],np.cross(v[f[:,1]],v[f[:,2]])).sum()/6)
                analytic_polygon_volume=100**3-100*12*20**2*math.sin(2*math.pi/24)
                assert abs(vol-analytic_polygon_volume)<1e-6
                assert ray_hits(v,f,50,50)==[], 'hole obstructed'
                assert ray_hits(v,f,10,10)==[0,100], 'outer cube not closed'
            # Header corruption is not accepted.
            try:parse_container(b'\x00'+src.read_bytes()[1:])
            except K3Error:pass
            else:raise AssertionError('bad signature accepted')
            print('PASS:',name)
    print('All three regression fixtures passed.')

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('fixtures',nargs='?',type=Path,default=Path(__file__).parent);run(p.parse_args().fixtures)
