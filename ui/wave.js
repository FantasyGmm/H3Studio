/* Parametric light field. Draw only while the empty monitor is on screen. */
(()=>{
const canvas=document.querySelector('#wave'), ctx=canvas.getContext('2d');
const reduced=matchMedia('(prefers-reduced-motion: reduce)');
let w,h,scale,raf,last=0;
function draw(t){
  const {sin,cos,exp,pow}=Math;
  ctx.clearRect(0,0,w,h);
  const px=w/940, py=h/500;
  ctx.setTransform(px,0,0,py,0,0);
  ctx.globalCompositeOperation='lighter';
  let seed=41;
  const random=()=> (seed=seed*16807%2147483647)/2147483647;
  for(let i=0;i<520;i++){
    const x=random()*940, y=random()*500, size=.45+random()**4*1.5;
    ctx.fillStyle=i%7?'rgba(215,228,239,.23)':'rgba(255,211,69,.52)';
    ctx.fillRect(x,y+3*sin(t+x),size,size)
  }
  // Dense fibers wind around two differently phased axes.
  for(let layer=0;layer<3;layer++){
    const n=layer===0?60:layer===1?86:47;
    for(let j=0;j<n;j++){
      const f=j/(n-1), a=f*3.6+layer*1.2, glow=pow(1-f,3);
      const phase=t*.37+layer*.83;
      const gray=layer===0;
      const grad=ctx.createLinearGradient(0,0,940,0);
      const color=gray?'157,180,211':layer===1?'255,207,55':'240,240,223';
      const power=gray?.09:layer===1?.15:.115;
      const alpha=power*(.5+glow*2.5);
      for(const [x,m] of [[0,.22],[.23,gray?.85:1],[.45,.55],[.74,1],[1,.23]]){
        grad.addColorStop(x,'rgba('+color+','+(alpha*m)+')')
      }
      ctx.strokeStyle=grad;ctx.lineWidth=.72+glow*.38;ctx.beginPath();
      for(let k=0;k<=135;k++){
        const x=k*7, u=x/940;
        const y=248+(gray?-32:layer===2?20:0)+
          (gray?72:57)*sin(u*7.4+phase+f*2.05)+
          70*sin(u*5.5-1.06+phase*.27+f*.8)+
          (42+27*cos(u*4+t*.42))*sin(u*10.5+a+phase*.47)+
          23*cos(14*u-t*.44+f*3.6)+
          (f-.5)*(115+55*cos(6.28*u+phase))-
          (layer===1?36:0)*exp(-pow((u-.71)*6,2));
        ctx.lineTo(x,y);
        if((j+k)%4===0 && random()>.6){
          const r=.6+random()*1.1;
          ctx.fillStyle=gray?'rgba(202,219,235,.34)':'rgba(255,225,140,.52)';
          ctx.fillRect(x,y+sin(k*j)*random()**3*38,r,r)
        }
      }
      ctx.stroke();
    }
  }
  ctx.resetTransform();
}
function frame(ms){
 if(document.hidden||!canvas.offsetWidth||reduced.matches){raf=0;return}
 if(canvas.dataset.busy!=='yes'&&ms-last>65){draw(ms*.001);last=ms}
 raf=requestAnimationFrame(frame);
}
function resize(){
 if(!canvas.offsetWidth)return;
 scale=Math.min(devicePixelRatio,1.5);
 w=canvas.width=canvas.offsetWidth*scale;h=canvas.height=canvas.offsetHeight*scale;
 draw(performance.now()*.001);if(!raf)raf=requestAnimationFrame(frame);
}
new ResizeObserver(resize).observe(canvas);
document.addEventListener('visibilitychange',resize);
reduced.addEventListener('change',resize);
})();
