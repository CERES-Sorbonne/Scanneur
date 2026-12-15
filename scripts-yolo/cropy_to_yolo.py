import argparse,collections,json,os,shutil
import cv2

p=argparse.ArgumentParser(description='Build a YOLO detection dataset from .cropy / .scanproj projects')
p.add_argument('projects',nargs='+')
p.add_argument('--out',required=True,help='dataset folder (wiped first)')
p.add_argument('--viewed-only',action='store_true',help='keep only images marked as viewed')
p.add_argument('--val-dirs',default='',help='comma separated folder names whose images go to val')
p.add_argument('--val-every',type=int,default=10,help='without --val-dirs, every Nth image goes to val')
p.add_argument('--max-side',type=int,default=1600)
p.add_argument('--name',default='photo',help='class name')
a=p.parse_args()

out=os.path.abspath(a.out)+'/'
shutil.rmtree(out,ignore_errors=True)
for sp in ('train','val'):
    for k in ('images','labels'): os.makedirs(out+f'{k}/{sp}')
val_dirs={d for d in a.val_dirs.split(',') if d}

items=[]
for f in a.projects:
    proj=json.load(open(f))
    root=proj['folder'].rstrip('/')+'/'
    for it in proj['items']: items.append((root,it))
items.sort(key=lambda x:x[1]['path'])

cnt=collections.Counter()
kept=0
for root,it in items:
    if a.viewed_only and not it.get('viewed'): cnt['skip_unviewed']+=1; continue
    # zones None without ignore means the image was never detected nor reviewed
    if it['zones'] is None and not it['ignored']: cnt['skip_no_zones']+=1; continue
    rel=os.path.relpath(it['path'],root)
    parts=rel.split(os.sep)
    if val_dirs: sp='val' if val_dirs & set(parts[:-1]) else 'train'
    else: sp='val' if kept%a.val_every==a.val_every//2 else 'train'
    kept+=1
    im=cv2.imread(it['path'])
    if im is None: cnt['skip_unreadable']+=1; continue
    h,w=im.shape[:2]
    s=min(1,a.max_side/max(w,h))
    if s<1: im=cv2.resize(im,(round(w*s),round(h*s)),interpolation=cv2.INTER_AREA)
    name='__'.join(parts).replace(' ','_')
    cv2.imwrite(out+f'images/{sp}/{name}.jpg',im,[cv2.IMWRITE_JPEG_QUALITY,92])
    lines=[]
    for z in ([] if it['ignored'] else it['zones']):
        xs=[min(max(c['x']/w,0),1) for c in z]; ys=[min(max(c['y']/h,0),1) for c in z]
        lines.append(f'0 {(min(xs)+max(xs))/2:.6f} {(min(ys)+max(ys))/2:.6f} {max(xs)-min(xs):.6f} {max(ys)-min(ys):.6f}')
    open(out+f'labels/{sp}/{name}.txt','w').write(''.join(l+'\n' for l in lines))
    cnt[sp]+=1; cnt[sp+'_boxes']+=len(lines); cnt[sp+'_empty']+=not lines
open(out+'data.yaml','w').write(f'path: {out}\ntrain: images/train\nval: images/val\nnames:\n  0: {a.name}\n')
print(dict(cnt))
