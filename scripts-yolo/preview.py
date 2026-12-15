import argparse,random
import cv2,numpy as np
from ultralytics import YOLO

p=argparse.ArgumentParser(description='Draw a model predictions on a grid of images')
p.add_argument('model')
p.add_argument('images',nargs='+')
p.add_argument('--out',default='preview.jpg')
p.add_argument('--n',type=int,default=16,help='random sample size when more images are given')
p.add_argument('--conf',type=float,default=0.25)
p.add_argument('--imgsz',type=int,default=1024)
a=p.parse_args()

paths=a.images if len(a.images)<=a.n else sorted(random.sample(a.images,a.n))
T=400
tiles=[]
for path,r in zip(paths,YOLO(a.model).predict(paths,imgsz=a.imgsz,conf=a.conf,verbose=False,stream=True)):
    im=r.orig_img; s=T/max(im.shape[:2]); im=cv2.resize(im,None,fx=s,fy=s)
    for b,c in zip(r.boxes.xyxy.cpu().numpy(),r.boxes.conf.cpu().numpy()):
        x1,y1,x2,y2=(b*s).astype(int); cv2.rectangle(im,(x1,y1),(x2,y2),(0,0,255),3)
        cv2.putText(im,f'{c:.2f}',(x1+5,y2-8),0,0.6,(0,0,255),2)
    cv2.putText(im,path.rsplit('/',1)[-1][-20:],(5,22),0,0.6,(0,160,0),2)
    t=np.full((T,T,3),255,np.uint8); t[:im.shape[0],:im.shape[1]]=im; tiles.append(t)
while len(tiles)%4: tiles.append(np.full((T,T,3),255,np.uint8))
cv2.imwrite(a.out,np.vstack([np.hstack(tiles[i:i+4]) for i in range(0,len(tiles),4)]))
print(a.out)
