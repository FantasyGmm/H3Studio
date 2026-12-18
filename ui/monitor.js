'use strict';

function createMonitor(){
  const storeKey='h3.monitor';
  const defaults=['cpu','gpu','ram','vram','temp'];
  const names={
    cpu:['CPU','CPU 负载'],gpu:['GPU','GPU 负载'],ram:['RAM','内存'],vram:['VRAM','显存'],
    temp:['TEMP','GPU 温度'],power:['PWR','GPU 功耗'],clock:['GCLK','GPU 频率'],
    core:['CPU MHz','CPU 频率'],enc:['ENC','硬件编码'],dec:['DEC','硬件解码'],
    read:['R / S','硬盘读取'],write:['W / S','硬盘写入'],down:['NET ↓','网络下行'],up:['NET ↑','网络上行']
  };
  let saved;
  try{saved=JSON.parse(localStorage.getItem(storeKey))}catch{}
  const selected=Array.isArray(saved?.keys)?[...new Set(saved.keys.filter(k=>Object.keys(names).includes(k)))]:[];
  let options={enabled:saved?.enabled!==false,interval:[1000,2000,5000,10000].includes(saved?.interval)?saved.interval:2000,keys:selected.length?selected:defaults};
  const bar=$('monitor'),tip=$('meterTip'),panel=$('monitorPanel'),enabled=$('monitorEnabled');
  let data={},history=[],latest,hover='',busy=false,ready=false,interval=0;
  let draft=new Set(),visibleKeys='',tipTimer;
  const format=(v,d=0)=>Number(v.toFixed(d)).toString();
  function speed(x){
    let i=0;
    while(x>=1024 && i<3){x/=1024;i++}
    return format(x,i&&x<100?1:0)+' '+['B','KB','MB','GB'][i]+'/s'
  }
  function readings(frame){
    const g=frame.gpu,m={};
    const put=(key,value,text,detail='',ratio=null)=>{
      if(!Number.isFinite(value))return;
      const [short,label]=names[key];
      m[key]={value,text,detail,ratio,short,label,level:ratio===null?'neutral':ratio>=90?'high':ratio>=70?'warm':'normal'}
    };
    const load=(key,v,device)=>{if(Number.isFinite(v))put(key,v,format(v)+'%',device,v)};
    const memory=(key,pair)=>{
      if(!pair||pair[1]<=0)return;
      const [used,total]=pair.map(v=>v/1073741824),ratio=used/total*100;
      put(key,ratio,format(ratio)+'%',format(used,1)+' / '+format(total,1)+' GiB',ratio)
    };
    const device=[g.name,g.source].filter(Boolean).join(' · ');
    load('cpu',frame.cpu,frame.processor);
    load('gpu',g.busy,device);
    memory('ram',frame.ram);
    if(frame.unified && m.ram){m.ram.label='统一内存';m.ram.short='UMA'}
    if(!frame.unified)memory('vram',g.memory);
    if(Number.isFinite(g.temp))put('temp',g.temp,format(g.temp)+'°C',device,g.temp);
    if(Number.isFinite(g.watts))put('power',g.watts,format(g.watts,1)+' W',device);
    if(Number.isFinite(g.mhz))put('clock',g.mhz,format(g.mhz)+' MHz',device);
    if(Number.isFinite(frame.mhz))put('core',frame.mhz,frame.mhz+' MHz',frame.processor+' · 系统报告的最高核心频率');
    load('enc',g.encode,device);
    load('dec',g.decode,device);
    if(frame.disk){put('read',frame.disk[0],speed(frame.disk[0]));put('write',frame.disk[1],speed(frame.disk[1]))}
    if(frame.network){put('down',frame.network[0],speed(frame.network[0]));put('up',frame.network[1],speed(frame.network[1]))}
    return m
  }

  // The time axis uses real sample times. Missing readings break a line.
  function curve(key,large){
    const width=large?194:44,height=large?31:18;
    const series=history.slice(large?-50:-20);
    const end=series.at(-1).time,span=Math.max(end-series[0].time,(large?15:8)*interval);
    const peak=data[key].ratio===null?Math.max(1,...series.map(p=>p[key]||0))*1.1:100;
    let d='',join=false,x=0,y=0;
    for(const p of series){
      if(!Number.isFinite(p[key])){join=false;continue}
      x=(2+(width-4)*(1-(end-p.time)/span)).toFixed(1);
      y=(height-2-Math.min(1,p[key]/peak)*(height-4)).toFixed(1);
      d+=(join?'L':'M')+x+' '+y;
      join=true
    }
    return '<svg aria-hidden="true" viewBox="0 0 '+width+' '+height+'" class="spark" preserveAspectRatio="none"><path d="'+d+'"/><circle cx="'+x+'" cy="'+y+'" r="1.8"/></svg>'
  }
  function ring(k){
    const ratio=data[k].ratio;
    if(ratio===null||k==='temp')return '';
    return '<svg class="gauge" aria-hidden="true" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9.5"/><circle cx="12" cy="12" r="9.5" pathLength="100" stroke-dasharray="'+ratio.toFixed(2)+' 100"'+(ratio===0?' opacity="0"':'')+'/></svg>'
  }
  function renderBar(){
    const space=$('meters').clientWidth-76;
    const count=Math.max(1,Math.floor(space/126));
    const show=options.keys.filter(k=>data[k]).slice(0,count);
    bar.hidden=!options.enabled||!show.length||!history.length;
    if(bar.hidden){hideTip();return}
    const key=show.join(',');
    if(key!==visibleKeys){
      visibleKeys=key;
      bar.innerHTML=show.map(k=>'<span class="meter" data-sensor="'+k+'"></span>').join('');
      if(!show.includes(hover))hideTip()
    }
    for(const item of bar.children){
      const k=item.dataset.sensor,m=data[k];
      item.dataset.level=m.level;
      item.innerHTML=ring(k)+'<span class="meterNumber"><small>'+m.short+'</small><b>'+m.text+'</b></span>'+curve(k,false)
    }
    if(!tip.hidden)showTip()
  }
  function renderPanel(){
    $('monitorDevices').textContent=[latest.processor,latest.gpu.source?[latest.gpu.name,latest.gpu.source].filter(Boolean).join(' · '):''].filter(Boolean).join('　/　');
    $('monitorRate').textContent=(interval/1000)+' 秒';
    $('charts').innerHTML=Object.entries(data).map(([k,m])=>
      '<div class="chart" data-level="'+m.level+'"><div><span>'+m.label+'</span><b>'+m.text+'</b></div>'+curve(k,true)+
      (k==='ram'||k==='vram'?'<small>'+m.detail+'</small>':'')+'</div>').join('')
  }
  function receive({payload}){
    if(!options.enabled)return;
    latest=payload;
    data=readings(payload);
    const point={time:performance.now()};
    for(const [k,m] of Object.entries(data))point[k]=m.value;
    history.push(point);
    if(history.length>50)history.shift();
    renderBar();
    if(panel.open)renderPanel();
    if($('prefs').open&&!$('monitorPrefs').hidden)choices()
  }
  function hideTip(){clearTimeout(tipTimer);hover='';tip.hidden=true}
  function showTip(){
    const m=data[hover],target=bar.querySelector('[data-sensor="'+hover+'"]');
    if(!m||!target||panel.open)return hideTip();
    const rect=target.getBoundingClientRect();
    tip.hidden=false;
    tip.textContent=m.label+'　'+m.text+(m.detail?'\\n'+m.detail:'');
    tip.style.left=Math.min(innerWidth-tip.offsetWidth/2-12,Math.max(tip.offsetWidth/2+12,rect.left+rect.width/2))+'px'
  }
  bar.onpointerover=e=>{
    const item=e.target.closest('.meter');
    if(!item||item.dataset.sensor===hover)return;
    hideTip();hover=item.dataset.sensor;tipTimer=setTimeout(showTip,175)
  };
  bar.onpointerleave=hideTip;
  bar.onclick=()=>{hideTip();renderPanel();panel.showModal()};
  panel.onclick=e=>{
    if(e.target!==panel)return;
    const r=panel.getBoundingClientRect();
    if(e.clientX<r.left||e.clientX>r.right||e.clientY<r.top||e.clientY>r.bottom)panel.close()
  };
  new ResizeObserver(renderBar).observe($('meters'));

  function selectTab(monitor){
    $('paths').hidden=monitor;$('monitorPrefs').hidden=!monitor;
    $('monitorTab').classList.toggle('selected',monitor);$('pathsTab').classList.toggle('selected',!monitor);
    if(monitor)choices()
  }
  function choices(){
    $('monitorOptions').hidden=!enabled.checked;
    const list=Object.keys(names).filter(k=>data[k]||!latest&&['cpu','ram'].includes(k));
    const box=$('meterChoices');
    if(box.dataset.keys!==list.join(',')){
      box.dataset.keys=list.join(',');
      box.innerHTML=list.map(k=>'<button class="sensorChoice" data-sensor="'+k+'"><span></span>'+(data[k]?.label||names[k][1])+'</button>').join('')
    }
    for(const el of box.children)el.setAttribute('aria-pressed',draft.has(el.dataset.sensor))
  }
  $('meterChoices').onclick=e=>{
    const item=e.target.closest('button');
    if(!item)return;
    const key=item.dataset.sensor;
    if(draft.has(key)){
      if(!Object.keys(data).some(k=>k!==key&&draft.has(k)))return;
      draft.delete(key)
    }else draft=new Set([key,...draft]);
    choices()
  };
  enabled.onchange=choices;
  $('resetMeters').onclick=()=>{draft=new Set(defaults);choices()};
  $('monitorTab').onclick=()=>selectTab(true);
  $('pathsTab').onclick=()=>selectTab(false);
  $('tuneMeters').onclick=()=>{panel.close();$('settings').click();selectTab(true)};
  function update(){
    const next=options.enabled?Math.max(options.interval,busy?5000:0):0;
    if(!ready||next===interval)return;
    interval=next;
    invoke('set_monitor',{interval}).catch(err=>{interval=0;console.error(err)});
    if(!interval){history=[];hideTip();bar.hidden=true}
    if(panel.open)renderPanel()
  }
  window.__TAURI__.event.listen('hardware-sample',receive).then(()=>{ready=true;update()}).catch(console.error);
  return {
    busy(value){busy=value;update()},
    prepare(){
      enabled.checked=options.enabled;$('monitorInterval').value=options.interval;
      draft=new Set(options.keys);selectTab(false);hideTip()
    },
    save(){
      options={enabled:enabled.checked,interval:num('monitorInterval'),keys:[...draft]};
      try{localStorage.setItem(storeKey,JSON.stringify(options))}catch{}
      update();
      if(history.length)renderBar()
    }
  }
}
