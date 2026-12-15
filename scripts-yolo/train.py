import argparse,os,shutil
from ultralytics import YOLO


def main():
    p=argparse.ArgumentParser(description='Train a YOLO detector and export it to ONNX for Cropy')
    p.add_argument('data',help='data.yaml produced by cropy_to_yolo.py')
    p.add_argument('--name',required=True)
    p.add_argument('--model',default='yolo11n.pt',help='starting weights: yolo11n.pt, yolo11s.pt or a previous .pt')
    p.add_argument('--runs',default='runs')
    p.add_argument('--out',default='models',help='where best .pt and .onnx are copied')
    p.add_argument('--epochs',type=int,default=200)
    p.add_argument('--patience',type=int,default=50)
    p.add_argument('--batch',type=int,default=8)
    p.add_argument('--imgsz',type=int,default=1024)
    p.add_argument('--no-mosaic',action='store_true',help='for one zone per page (text blocks); keep mosaic for multi-photo pages')
    a=p.parse_args()

    kw=dict(mosaic=0.0,close_mosaic=0,scale=0.3,translate=0.1,degrees=2) if a.no_mosaic else dict(close_mosaic=30)
    YOLO(a.model).train(data=a.data,epochs=a.epochs,patience=a.patience,batch=a.batch,imgsz=a.imgsz,workers=4,
                        project=os.path.abspath(a.runs),name=a.name,exist_ok=True,**kw)

    os.makedirs(a.out,exist_ok=True)
    pt=os.path.join(a.out,a.name+'.pt')
    shutil.copy(os.path.join(a.runs,a.name,'weights','best.pt'),pt)
    onnx=YOLO(pt).export(format='onnx',imgsz=a.imgsz,simplify=True)
    print('model:',pt,onnx)


# dataloader workers re-import this file under the forkserver/spawn start methods
if __name__=='__main__':
    main()
