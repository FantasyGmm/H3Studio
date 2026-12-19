'use strict';
function createExports(){
  const codecs={mp4:['h264','hevc','av1'],mov:['h264','hevc','prores'],mkv:['h264','hevc','av1','vp9','native'],webm:['vp9','av1','native'],avi:['mpeg4'],ts:['h264','hevc']};
  const names={h264:'H.264',hevc:'H.265',av1:'AV1',vp9:'VP9',mpeg4:'MPEG-4',prores:'ProRes',native:'VP9 原生'};
  const full={h264:'H.264 / AVC',hevc:'H.265 / HEVC',prores:'Apple ProRes',mpeg4:'MPEG-4 Part 2'};
  const rates=[12,15,23.976,24,25,29.97,30,48,50,59.94,60,90,120];
  const initial={format:'mp4',export:{encoder:'cpu',decoder:'cpu',device:'',codec:'h264',fps:24000,motion:'off',flow_quality:'medium',fallback:true,nvdec:false,quality:18,bitrate:0,cbr:false,speed:2,gop:0,depth:8,audio:192,profile:2,keep:false,hdr:'off',peak:1000,strict_hdr:false,strength:100,vsr_quality:18,vqe:0}};
  const enc={cpu:'CPU',auto:'自动',nvenc:'NVENC',amf:'AMF',qsv:'QSV'};
  const dec={cpu:'CPU',auto:'自动',nvdec:'NVDEC',amf:'AMF',qsv:'QSV'};
  const scaleNames={auto:'自动',vfx:'RTX VSR · AI',vpl:'Intel VPL · AI 超分',cpu:'CPU · Lanczos',cuda:'NVIDIA · CUDA Lanczos',vulkan:'通用 GPU · EWA Lanczos',amd:'AMD · AMF 超分',qsv:'Intel · 硬件缩放',rtx:'RTX VSR · FFmpeg',rtxdriver:'RTX VSR · 驱动'};
  const motionNames={auto:'自动插帧',vfx:'RTX VFG · AI 插帧',vpl:'Intel VPL · AI 插帧',cpu:'CPU · 运动补偿',nvidia:'NVIDIA 光流',amd:'AMD AMF · 2×',qsv:'QSV · 帧率转换'};
  const hdrNames={auto:'自动 · HDR10',vfx:'RTX TrueHDR',vulkan:'Vulkan · 逆色调映射',cpu:'CPU · BT.2446 A',sdr:'HDR → SDR'};
  const presets={nvenc:['极速','更快','快速','均衡','精细','更精细','最高质量'].map((v,i)=>'P'+(i+1)+' · '+v),amf:['快速 · Speed','均衡 · Balanced','画质 · Quality'],qsv:['Veryfast','Faster','Fast','Medium','Slow','Slower','Veryslow'],auto:['快速','均衡','画质']};
  const defaultCaps={devices:[],cpu:true,cpu_motion:true};
  let reportProgress=null,stage='',complete=false;
  let current=initial,target=null,caps=defaultCaps,meta=null,loading=null,session=0,edited=false,pending=false;
  const val=id=>$(id).value;
  const active=id=>$(id).checked;
  const visible=(id,on)=>$(id).closest('label').hidden=!on;
  const toggle=(id,on)=>$(id).closest('.row').hidden=!on;
  const fps=s=>(s.export?.fps??24000)/1000;
  const rate=n=>({23.976:24000/1001,29.97:30000/1001,59.94:60000/1001,119.88:120000/1001}[n]??n);
  const getRate=()=>num('fps')||num('customFps');
  const inputRate=()=>meta?meta.fps/1000:!target||target.master?24:target.status==='done'?fps(target.spec):(target.source_fps||24000)/1000;
  const card=()=>caps.devices.find(d=>d.id===val('device'))||{encoders:[],decoders:[],scalers:[],motion:[],hdr:[]};
  const hardware=()=>val('encoder')!=='cpu';
  const outputHDR=()=>!['off','sdr'].includes(val('hdr'))||meta?.hdr&&val('hdr')!=='sdr';
  const native=()=>val('codec')==='native';
  const sourceSize=()=>meta?.size||(!target?generatedDimensions(tuning.current()):target.master?generatedDimensions(target.spec):target.status==='done'?outputDimensions(target.spec,target.source_size):target.source_size||generatedDimensions(target.spec));
  const label=(key,dict)=>[key,dict[key]];
  function fill(id,items,value){
    const el=$(id);el.replaceChildren(...items.map(([k,n])=>new Option(n,String(k))));
    if(items.some(([k])=>String(k)===String(value)))el.value=value;
  }
  function summary(s){
    const o=s.export,codec=o?.codec;
    const name=codec?names[codec]:s.format==='mkv'?'无损 VP9':'原生 VP9';
    return [s.format.toUpperCase(),name+(o?.encoder&&o.encoder!=='cpu'?' '+enc[o.encoder]:''),fps(s)+' FPS',hdrNames[o?.hdr]&&o.hdr!=='sdr'?'HDR10':''].filter(Boolean).join(' · ');
  }
  function description(s){
    const o=s.export;
    if(!o)return summary(s)+(s.format==='webm'?' · Opus':' · PCM');
    const q={nvenc:'CQ',amf:'QP',qsv:'ICQ',auto:'质量'}[o.encoder]||(o.codec==='mpeg4'?'Q':'CRF');
    const quality=o.codec==='prores'?['422 Proxy','422 LT','422','422 HQ'][o.profile]:o.bitrate?(o.cbr?'CBR ':'')+o.bitrate+' kbps':q+' '+o.quality;
    const decoder=o.nvdec?'nvdec':o.decoder||'cpu';
    return [summary(s),quality,presets[o.encoder]?.[o.speed],o.depth+' bit',dec[decoder]+' 解码',motionNames[o.motion],o.resize&&scaleNames[o.resize.method]+' '+o.resize.percent/100+'×',o.resize?.method==='vfx'?'强度 '+o.strength+'%':'',hdrNames[o.hdr],o.hdr==='vfx'?o.peak+' nit':'',o.vqe?'VQE '+o.vqe+'%':'',o.gop?'GOP '+o.gop:'',!o.audio?'静音':''].filter(Boolean).join(' · ');
  }
  function load(s){
    const o=s.export?{...s.export,nvdec:false,decoder:'cpu'}:null;
    if(o&&(o.fps<=24000||o.motion==='amd'&&o.fps!==48000))o.motion='off';
    current={format:s.format,export:o};
    $('outputButton').title=description(current);
    $('outputText').textContent=summary(current).replace(/ (NVENC|AMF|QSV)/,'');
  }
  const result=j=>summary(j.actual_export?{...j.spec,export:j.actual_export}:j.spec)+(j.fallback_reasons?.length||j.actual_export&&!j.fallback_reasons?' · 已回退':'');
  function panel(enhance){
    for(const k of ['codec','effects']){
      const chosen=(k==='effects')===enhance;
      $(k+'Tab').classList.toggle('selected',chosen);
      $(k+'Tab').setAttribute('aria-pressed',String(chosen));
      $(k+'Panel').hidden=!chosen;
    }
    $('exportBody').scrollTop=0;
  }
  click('codecTab',()=>panel(false));click('effectsTab',()=>panel(true));
  function codecsFor(format){
    return codecs[format].filter(c=>hardware()?card().encoders.some(key=>key.startsWith(c+':')):!target||c!=='native');
  }
  function loadDevices(o){
    const choices=caps.devices.filter(d=>d.encoders.length||d.decoders.length||d.scalers.length||d.motion.length||d.hdr.length||d.vqe);
    fill('device',choices.map(d=>[d.id,d.name+(choices.filter(i=>i.name===d.name).length>1?' · '+(d.index+1):'')]),o.device);
    visible('device',choices.length>1);
    const d=card();
    const encs=[['cpu','软件编码 · CPU']];
    if(d.encoders.length){
      encs.push(['auto','自动 · 优先硬件']);
      const k={nvidia:'nvenc',amd:'amf',intel:'qsv'}[d.vendor];
      encs.push([k,{nvenc:'NVIDIA',amf:'AMD',qsv:'Intel'}[k]+' · '+enc[k]]);
    }
    fill('encoder',encs,o.encoder);
    const decs=[['cpu','软件解码 · CPU']];
    if(meta&&!meta.rgb&&d.decoders.includes(meta.codec+':'+meta.depth)){
      const k={nvidia:'nvdec',amd:'amf',intel:'qsv'}[d.vendor];
      decs.push(['auto','自动 · 优先硬件'],[k,dec[k]+' 硬件解码']);
    }
    fill('decoder',decs,o.nvdec?'nvdec':o.decoder);
    visible('decoder',decs.length>1);
    $('encoder').closest('label').classList.toggle('wide',decs.length===1&&choices.length<2);
    $('device').closest('label').classList.toggle('wide',decs.length>1);
    $('probeStatus').textContent=loading?stage:d.name||(!caps.ffmpeg&&caps!==defaultCaps?'未找到 FFmpeg':'');
    $('probeStatus').title=d.name||'';
    $('reprobe').disabled=!!loading;
  }
  function setup(o,format){
    const e=val('encoder'),hw=hardware();
    const formats=Object.keys(codecs).filter(f=>codecsFor(f).length);
    fill('format',formats.map(f=>[f,f==='ts'?'MPEG-TS':f.toUpperCase()]),format);
    const fmt=val('format');
    fill('codec',codecsFor(fmt).map(c=>[c,c==='native'?(fmt==='mkv'?'原生 VP9 · 无损':'原生 VP9'):full[c]||names[c]]),o.codec);
    const c=val('codec'),pro=c==='prores',mpeg=c==='mpeg4',pcm=pro&&fmt==='mov';
    $('tuning').hidden=native();$('effectsTab').disabled=native();
    if(native()){panel(false);$('fps').value=24;}
    $('fps').disabled=native();
    visible('profile',pro);for(const id of ['rc','gop'])visible(id,!pro);visible('speed',!pro&&!mpeg);
    const software=['h264','hevc'].includes(c)?['ultrafast','veryfast','medium','slow','veryslow']:['8','6','4','3','2'];
    const speed=presets[e]||software.map((v,i)=>['极速','快速','均衡','慢速','极慢'][i]+' · '+v);
    fill('speed',speed.map((v,i)=>[i,v]),Math.min(o.speed,speed.length-1));
    const min=mpeg||hw?1:0,max=mpeg?31:e==='nvenc'&&c==='av1'?63:51;
    const q={nvenc:'CQ',amf:'QP',qsv:'ICQ',auto:'质量'}[e]||(mpeg?'Q':'CRF');
    $('quality').min=min;$('quality').max=max;
    $('qualityLabel').textContent=(e==='auto'?'质量':'质量 · '+q)+' ('+min+'–'+max+')';
    $('quality').value=Math.max(min,Math.min(max,o.quality));
    const rc=hw?[['quality','恒定质量 · '+q],['bitrate','可变码率 · VBR'],['cbr','固定码率 · CBR']]:[['quality','恒定质量'],['bitrate','目标码率']];
    fill('rc',rc,o.bitrate?(hw&&o.cbr?'cbr':'bitrate'):'quality');
    $('bitrate').value=o.bitrate||8000;$('gop').value=o.gop||'';$('profile').value=o.profile;
    const depths=hw?[8,10].filter(n=>card().encoders.includes(c+':'+n)):pro?[10]:['h264','hevc','av1','vp9'].includes(c)?[8,10]:[8];
    fill('depth',depths.map(n=>[n,(pro?'4:2:2':'4:2:0')+' · '+n+' bit']),o.depth);
    const ac=fmt==='webm'?'Opus':fmt==='avi'?'MP3':'AAC';
    const audio=pcm?[[192,'PCM · 24 bit']]:[96,128,160,192,256,320].map(v=>[v,ac+' · '+v+' kbps']);
    fill('audio',[...audio,[0,'静音']],o.audio);
    showQuality();enhance(o);
  }
  function showQuality(){
    const q=val('rc')==='quality',pro=val('codec')==='prores';
    visible('quality',q&&!pro);visible('bitrate',!q&&!pro);
  }
  function motion(wanted){
    const d=card(),to=rate(getRate()),from=rate(inputRate());
    const allowed=d.motion.filter(m=>{
      if(meta?.hdr&&m!=='nvidia')return false;
      if(m==='amd'&&Math.abs(to-2*from)>=.00001)return false;
      if(m==='vpl'&&from===24&&to===60&&d.tests?.some(t=>t.key==='vpl:motion:24:60'&&!t.ok))return false;
      return !d.tests?.some(t=>t.key.toLowerCase()==='motion:'+m+':'+val('depth')&&!t.ok);
    });
    const opts=[['off',to===from?'原帧率':to<from?'常规 · 丢帧':'常规 · 重复帧']];
    if(to>from&&!native()){
      if(allowed.some(m=>m!=='qsv'))opts.push(label('auto',motionNames));
      for(const k of ['vfx','vpl','nvidia','amd','qsv'])if(allowed.includes(k))opts.push(label(k,motionNames));
      if(caps.cpu_motion&&!meta?.hdr)opts.push(label('cpu',motionNames));
    }
    fill('motion',opts,wanted);
    $('motionGroup').hidden=opts.length===1;
    $('fps').closest('label').classList.toggle('wide',opts.length===1);
  }
  function enhance(o){
    const d=card(),c=val('codec');
    const scales=d.scalers.filter(m=>(!meta?.hdr||['vulkan','cuda','qsv'].includes(m))&&
      (!['cuda','amd','vulkan','qsv','rtx','rtxdriver'].includes(m)||!d.tests?.some(t=>t.key.toLowerCase()==='scale:'+m+':'+val('depth')&&!t.ok)));
    const opts=[['off','关闭 · 原尺寸']];
    if(scales.length)opts.push(['auto','自动 · 优先硬件']);
    for(const k of ['vfx','vpl','cuda','rtx','rtxdriver','amd','qsv','vulkan'])if(scales.includes(k))opts.push(label(k,scaleNames));
    if(caps.cpu)opts.push(label('cpu',scaleNames));
    let saved=o.resize?.method;
    if(saved?.startsWith('rtx')&&!scales.includes(saved))saved=scales.find(m=>m.startsWith('rtx'));
    if(o.resize&&!opts.some(([k])=>k===saved))saved=o.fallback!==false&&caps.cpu?'cpu':'off';
    fill('scaler',opts,saved||'off');visible('scaler',opts.length>1);visible('scaleFactor',opts.length>1);
    $('scaleFactor').value=o.resize?.percent||200;
    const hdr=[['off',meta?.hdr?'保留原始 HDR':'关闭 · 保留原色彩']];
    if(meta?.hdr){if(caps.sdr)hdr.push(label('sdr',hdrNames));}
    else if(!meta?.linear&&['mp4','mov','mkv','webm','ts'].includes(val('format'))&&codecsFor(val('format')).some(k=>['hevc','av1'].includes(k)&&(!hardware()||d.encoders.includes(k+':10')))){
      if(d.hdr.length)hdr.push(label('auto',hdrNames));
      for(const k of ['vfx','vulkan'])if(d.hdr.includes(k))hdr.push(label(k,hdrNames));
      if(caps.cpu_hdr)hdr.push(label('cpu',hdrNames));
    }
    fill('hdr',hdr,o.hdr);visible('hdr',hdr.length>1||meta?.hdr);
    if(outputHDR()&&(!['hevc','av1'].includes(c)||!Array.from($('depth').options).some(el=>el.value==='10'))&&!meta?.hdr)$('hdr').value='off';
    if(outputHDR()&&Array.from($('depth').options).some(el=>el.value==='10'))$('depth').value=10;
    $('vqe').value=d.vqe&&!meta?.hdr&&o.vqe?10:0;visible('vqe',d.vqe&&!meta?.hdr);
    motion(o.motion);update();
  }
  function update(){
    const n=native(),scale=!n&&val('scaler')!=='off',hdr=val('hdr'),flow=val('motion');
    const gpu=hardware()||val('decoder')!=='cpu'||!['cpu','off'].includes(flow)||scale&&val('scaler')!=='cpu'||!['off','sdr','cpu'].includes(hdr)||num('vqe');
    $('customFps').hidden=num('fps')!==0;
    $('flowQuality').hidden=!['nvidia','amd','vfx'].includes(flow);
    $('scaleFactor').disabled=!scale;
    $('depth').disabled=$('depth').options.length===1||outputHDR();
    for(const id of ['strength','vsrQuality'])visible(id,val('scaler')==='vfx');
    visible('peak',hdr==='vfx');visible('vqeStrength',num('vqe')>0);
    toggle('strictHdr',!n&&outputHDR());toggle('cpuFallback',!n&&gpu);toggle('keep',!n&&!target);
    const input=sourceSize(),size=scale?scaledDimensions(input,num('scaleFactor')):input;
    const seconds=meta?.duration??(target?frameTotal(target.spec):frameTotal({mode,assets:sources[mode],frames:num('frames')}))/24;
    const count=Math.max(1,Math.round(seconds*rate(getRate())));
    const invalid=size.some(v=>v>8192)?'放大后宽高上限为 8192':outputHDR()&&(!['hevc','av1','vp9','prores'].includes(val('codec'))||num('depth')!==10)?'保留 HDR 需要兼容的 10 位编码':getRate()<1||getRate()>120?'1 – 120 FPS':'';
    $('applyExport').disabled=pending||!!invalid;
    $('exportStats').textContent=invalid||size.join(' × ')+'  ·  '+getRate()+' FPS  ·  '+count+' 帧'+(outputHDR()?'  ·  HDR':'');
  }
  function read(){
    const pro=val('codec')==='prores',q=val('rc')==='quality';
    return {device:val('device'),encoder:val('encoder'),decoder:val('decoder'),codec:val('codec'),nvdec:false,
      fps:Math.round(getRate()*1000),motion:val('motion'),flow_quality:val('flowQuality'),fallback:active('cpuFallback'),
      resize:val('scaler')==='off'?null:{method:val('scaler'),percent:num('scaleFactor')},
      hdr:val('hdr'),strict_hdr:!!outputHDR()&&active('strictHdr'),peak:num('peak')||1000,vsr_quality:num('vsrQuality')||18,
      strength:num('strength'),vqe:num('vqe')?num('vqeStrength'):0,
      quality:pro||!q?18:num('quality'),bitrate:pro||q?0:num('bitrate'),cbr:hardware()&&val('rc')==='cbr',
      speed:num('speed'),gop:pro?0:num('gop'),depth:num('depth'),profile:num('profile'),audio:num('audio'),keep:active('keep')&&!target};
  }
  function render(o,format){
    loadDevices(o);
    const out=o.fps/1000;
    fill('fps',[...rates.map(v=>[v,String(v)]),[0,'自定义']],rates.includes(out)?out:0);
    $('customFps').value=out;
    $('flowQuality').value=o.flow_quality||'medium';$('vsrQuality').value=o.vsr_quality||18;
    $('strength').value=o.strength??100;$('peak').value=o.peak||1000;$('vqeStrength').value=o.vqe||10;
    $('keep').checked=!!o.keep&&!target;$('cpuFallback').checked=o.fallback!==false;$('strictHdr').checked=!!o.strict_hdr;
    setup(o,format);
  }
  // Preload and the dialog share one request, including the latest partial result.
  function probe(refresh=false){
    if(loading)return loading;
    if(complete&&!refresh)return Promise.resolve(caps);
    const progress=new window.__TAURI__.core.Channel();
    stage='检测设备…';
    progress.onmessage=({catalog,stage:label})=>{
      if(loading!==request)return;
      stage=label+'…';
      if(!complete)caps=catalog;
      reportProgress?.();
    };
    const request=invoke('export_devices',{refresh,progress}).then(found=>{
      complete=true;
      caps=found;
      return found;
    }).finally(()=>{
      loading=null;stage='';
    });
    loading=request;
    return request;
  }
  function warmup(){
    // A silent failure can be retried when the user opens the dialog.
    probe().catch(e=>console.warn('导出设备预检测失败',e));
  }
  async function detect(refresh,o,format){
    const token=session;
    const job=target;
    let sourceReady=!job;
    if(complete&&!refresh&&!loading&&sourceReady)return;
    function sync(){
      if(edited)render(read(),val('format'));else render(o,format);
      // Preserve saved hardware options while their tests are still pending.
      pending=!edited&&!complete&&(
        val('encoder')!==o.encoder||val('decoder')!==(o.nvdec?'nvdec':o.decoder)||
        val('motion')!==o.motion||val('scaler')!==(o.resize?.method||'off')||
        val('hdr')!==o.hdr||!!num('vqe')!==!!o.vqe
      );
      update();
    }
    const task=probe(refresh);
    $('reprobe').disabled=true;
    $('probeStatus').textContent=stage||$('probeStatus').textContent;
    reportProgress=()=>{
      if(token!==session)return;
      $('probeStatus').textContent=stage;
      if(!complete&&sourceReady)sync();
    };
    if(sourceReady)sync();
    else{pending=true;update();}
    const source=job?invoke('export_source',{id:job.id}).catch(()=>null).then(found=>{
      if(token!==session)return;
      sourceReady=true;meta=found;sync();
    }):null;
    try{
      await Promise.all([task,source]);
      if(token!==session)return;
      pending=false;sync();
    }catch(e){
      if(token!==session)return;
      pending=false;update();
      $('probeStatus').textContent='检测失败';$('probeStatus').title=String(e);$('reprobe').disabled=false;
    }
  }
  async function open(job=null){
    if($('exportDialog').open)return;
    session++;target=job;meta=null;edited=false;pending=false;
    const s=job?.spec||current;
    const settings=job&&!s.export?initial:s;
    const o={...initial.export,...settings.export};
    if(!settings.export)o.codec='native';
    if(job?.status==='done'&&!job.master){o.resize=null;o.hdr='off';o.motion='off';o.vqe=0;}
    $('exportTitle').textContent=job?'重新导出':'导出设置';$('applyExport').textContent=job?'加入队列':'应用';
    panel(false);render(o,settings.format);$('exportDialog').showModal();$('exportBody').scrollTop=0;
    return detect(false,o,settings.format);
  }
  for(const name of ['input','change']){
    $('exportDialog').addEventListener(name,()=>{
      edited=true;
      if(pending&&(!target||meta)){pending=false;update();}
    });
  }
  $('exportDialog').addEventListener('close',()=>{session++;reportProgress=null});
  click('reprobe',()=>detect(true,read(),val('format')));
  click('softwareOnly',()=>{
    edited=true;if(!target||meta)pending=false;
    const o=read();
    if(o.resize)o.resize.method='cpu';
    if(o.motion!=='off')o.motion='cpu';
    if(!['off','sdr'].includes(o.hdr))o.hdr=caps.cpu_hdr?'cpu':'off';
    render({...o,device:'',decoder:'cpu',encoder:'cpu',vqe:0,cbr:false,speed:2},val('format'));
  });
  $('device').onchange=()=>render({...read(),encoder:hardware()?'auto':'cpu'},val('format'));
  $('encoder').onchange=()=>setup({...read(),speed:val('encoder')==='amf'||val('encoder')==='auto'?1:hardware()?3:2,quality:hardware()?21:18},val('format'));
  $('format').onchange=$('codec').onchange=()=>setup(read(),val('format'));
  $('rc').onchange=showQuality;
  $('fps').onchange=$('customFps').oninput=()=>{motion(val('motion'));update();};
  $('depth').onchange=()=>enhance(read());
  for(const id of ['decoder','motion','scaler','scaleFactor','vqe'])$(id).onchange=update;
  $('hdr').onchange=()=>{
    if(!outputHDR())return update();
    const ok=c=>['hevc','av1'].includes(c)&&(!hardware()||card().encoders.includes(c+':10'));
    const codec=ok(val('codec'))?val('codec'):codecsFor(val('format')).find(ok);
    if(codec)setup({...read(),codec,depth:10},val('format'));else update();
  };
  click('outputButton',()=>open());
  click('applyExport',async()=>{
    for(const el of all('#exportDialog input')){
      if(el.closest('label')?.hidden||el.hidden||el.disabled)continue;
      if(!el.checkValidity()){panel(!!el.closest('#effectsPanel'));el.scrollIntoView({block:'nearest'});el.reportValidity();return}
    }
    const options=native()?null:read(),format=val('format');
    if(options&&!hardware()&&options.decoder==='cpu'&&['cpu','off'].includes(options.motion)&&(!options.resize||options.resize.method==='cpu')&&['off','cpu','sdr'].includes(options.hdr)&&!options.vqe)options.device='';
    if(target){
      $('applyExport').disabled=true;
      try{await invoke('reexport',{id:target.id,format,options});selected=0;tab(false);await refresh();$('jobs').scrollTop=0;}
      finally{$('applyExport').disabled=false}
    }else{load({format,export:options});duration();}
    $('exportDialog').close()
  });
  return {load,open,warmup,summary,result,description,fps,initial,settings:()=>current}
}
