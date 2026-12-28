#include <math.h>
#define M(a,b) ((a)<(b)?(a):(b))
#define X(a,b) ((a)>(b)?(a):(b))
void draw(int w,int h,float *pic,float *depth,int n,float *v,int glass){
for(int i=0;i<n;i++,v+=21){
float *a=v,*b=v+7,*c=v+14;
float u=b[0]-a[0],t=b[1]-a[1],s=c[0]-a[0],r=c[1]-a[1],d=u*r-t*s;
if(d>=-1e-6 && (!glass||d<1e-6))continue;
int x0=X(0,M(a[0],M(b[0],c[0]))),x1=M(w-1,X(a[0],X(b[0],c[0]))),y0=X(0,M(a[1],M(b[1],c[1]))),y1=M(h-1,X(a[1],X(b[1],c[1])));
for(int y=y0;y<=y1;y++)for(int x=x0;x<=x1;x++){
float p=((x-a[0])*r-(y-a[1])*s)/d,q=((y-a[1])*u-(x-a[0])*t)/d,l=1-p-q;
if(p<-.00001||q<-.00001||l<-.00001)continue;
int j=y*w+x;float z=a[2]*l+b[2]*p+c[2]*q;
if(z<=depth[j])continue;
depth[j]=z;
for(int k=0;k<3;k++)pic[3*j+k]=pic[3*j+k]*(1-a[6])+a[6]*(a[k+3]*l+b[k+3]*p+c[k+3]*q);
}}}
