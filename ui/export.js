'use strict';
function createExports(){
  const codecs={
    mp4:['h264','hevc','av1'],mov:['h264','hevc','prores'],mkv:['h264','hevc','av1','vp9','native'],
    webm:['vp9','av1','native'],avi:['mpeg4'],ts:['h264','hevc']
  };
  const names={h264:'H.264',hevc:'H.265',av1:'AV1',vp9:'VP9',mpeg4:'MPEG-4',prores:'ProRes',native:'VP9 原生'};
  const full={h264:'H.264 / AVC',hevc:'H.265 / HEVC',prores:'Apple ProRes',mpeg4:'MPEG-4 Part 2'};
  const rates=[12,15,23.976,24,25,29.97,30,48,50,59.94,60,90,120];
  const initial={format:'mp4',export:{encoder:'cpu',codec:'h264',fps:24000,motion:'off',flow_quality:'medium',fallback:true,nvdec:false,quality:18,bitrate:0,cbr:false,speed:2,gop:0,depth:8,audio:192,profile:2,keep:false}};
  const nvCodecs=['h264','hevc','av1'];
  let devices={nvidia:true,amd:false,nvdec:true,nvenc:true};
  invoke('accelerators').then(caps=>{devices=caps}).catch(console.error);
  let current=initial,target=null,hardware=false,previousCodec='';
  const fps=s=>(s.export?.fps??24000)/1000;
  function summary(s){
    const codec=s.export?.codec;
    const label=codec?names[codec]:s.format==='mkv'?'无损 VP9':'原生 VP9';
    return s.format.toUpperCase()+' · '+label+(s.export?.encoder==='nvenc'?' NVENC':'')+' · '+fps(s)+' FPS'
  }
  function description(s){
    const o=s.export;
    if(!o)return summary(s)+(s.format==='webm'?' · Opus':' · PCM');
    const nv=o.encoder==='nvenc';
    const quality=o.codec==='prores'?['422 Proxy','422 LT','422','422 HQ'][o.profile]:
        o.bitrate?(nv?(o.cbr?'CBR ':'VBR '):'')+o.bitrate+' kbps':(nv?'CQ ':o.codec==='mpeg4'?'Q ':'CRF ')+o.quality;
    const motion={cpu:'CPU 运动补偿',nvidia:'NVIDIA 光流',amd:'AMD AMF 插帧'}[o.motion];
    const flow=['nvidia','amd'].includes(o.motion)?{fast:'快速',medium:'均衡',slow:'精细'}[o.flow_quality]:'';
    return [summary(s),quality,nv?'P'+(o.speed+1):'',o.depth+' bit',o.nvdec?'NVDEC 解码':'',motion,flow,o.gop?'GOP '+o.gop:'',!o.audio?'静音':''].filter(Boolean).join(' · ')
  }
  function load(s){
    const o=s.export?{...s.export,nvdec:false}:null;
    if(o&&(o.fps<=24000||o.motion==='amd'&&o.fps!==48000))o.motion='off';
    current={format:s.format,export:o};
    $('outputButton').title=summary(current);
    $('outputText').textContent=summary(current).replace(' NVENC','');
  }
  function fill(id,values,value){
    $(id).replaceChildren(...values.map(([v,title])=>new Option(title,String(v))));
    if(values.some(([v])=>String(v)===String(value)))$(id).value=value;
  }
  function codecList(preferred){
    const format=$('format').value;
    const available=codecs[format].filter(c=>hardware?nvCodecs.includes(c):!target||c!=='native');
    fill('codec',available.map(c=>[c,c==='native'?(format==='mkv'?'原生 VP9 · 无损':'原生 VP9'):full[c]||names[c]]),preferred)
  }
  function setEncoder(nv){
    hardware=nv;
    for(const id of ['cpu','nvenc']){
      const active=nv===(id==='nvenc');
      $(id).classList.toggle('selected',active);
      $(id).setAttribute('aria-pressed',String(active));
    }
    for(const option of $('format').options)option.disabled=nv&&!codecs[option.value].some(c=>nvCodecs.includes(c));
    if($('format').selectedOptions[0]?.disabled)$('format').value='mp4';
  }
  const getRate=()=>num('fps')||num('customFps');
  const inputRate=()=>!target||target.master?24:target.status==='done'?fps(target.spec):(target.source_fps||24000)/1000;
  const canDecode=()=>devices.nvdec&&target&&!target.master&&target.status==='done'&&['av1','hevc','h264','vp9'].includes(target.spec.export?.codec);
  function updateHardware(){
    const gpu=['nvidia','amd'].includes($('motion').value);
    $('flowQuality').hidden=!gpu;
    $('nvdec').closest('.row').hidden=!canDecode();
    $('cpuFallback').closest('.row').hidden=!(gpu||hardware||$('nvdec').checked);
  }
  function visibility(id,visible){$(id).closest('label').hidden=!visible}
  function updateStats(){
    const rate=getRate(),native=$('codec').value==='native';
    $('customFps').hidden=num('fps')!==0;
    const from=inputRate();
    $('motion').disabled=native||rate<=from;
    $('motion').options[0].textContent=rate===from?'原帧率':rate<from?'常规 · 丢帧':'常规 · 重复帧';
    const amd=$('motion').querySelector('[value=amd]');
    const nv=$('motion').querySelector('[value=nvidia]');
    nv.disabled=nv.hidden=!devices.nvidia&&$('motion').value!=='nvidia';
    amd.disabled=amd.hidden=(!devices.amd&&$('motion').value!=='amd')||Math.round(1000*rate)!==Math.round(2000*from);
    if($('motion').disabled||amd.disabled&&$('motion').value==='amd')$('motion').value='off';
    updateHardware();
    const frames=target?frameTotal(target.spec):frameTotal({mode,assets:sources[mode],frames:num('frames')});
    const realRate={23.976:24000/1001,29.97:30000/1001,59.94:60000/1001,119.88:120000/1001}[rate]||rate;
    const count=Math.max(1,Math.round(frames*realRate/24));
    const dims=outputDimensions(target?.spec||tuning.current()).join(' × ');
    $('exportStats').textContent=rate>0&&rate<=120?dims+'  ·  '+from+' → '+rate+' FPS  ·  '+count+' 帧':'1 – 120 FPS'
  }
  function showQuality(){
    const quality=$('rc').value==='quality',pro=$('codec').value==='prores';
    visibility('quality',quality&&!pro);visibility('bitrate',!quality&&!pro)
  }
  function setup(o){
    const c=$('codec').value,format=$('format').value;
    previousCodec=c;
    const pro=c==='prores',native=c==='native',mpeg=c==='mpeg4',pcm=pro&&format==='mov';
    $('tuning').hidden=native;
    $('fps').disabled=native;
    if(native)$('fps').value=24;
    visibility('profile',pro);
    for(const id of ['rc','gop'])visibility(id,!pro);
    visibility('speed',!pro&&!mpeg);
    const speeds=['h264','hevc'].includes(c)?['ultrafast','veryfast','medium','slow','veryslow']:['8','6','4','3','2'];
    const presets=hardware?['极速','更快','快速','均衡','精细','更精细','最高质量'].map((v,i)=>[i,'P'+(i+1)+' · '+v]):
      speeds.map((v,i)=>[i,['极速','快速','均衡','慢速','精细'][i]+' · '+v]);
    fill('speed',presets,o.speed);
    const min=mpeg||hardware?1:0,max=mpeg?31:hardware&&c==='av1'?63:51;
    $('quality').min=min;$('quality').max=max;
    $('qualityLabel').textContent='质量 · '+(hardware?'CQ':mpeg?'Q':'CRF')+' ('+min+'–'+max+')';
    $('quality').value=o.quality;
    const rc=hardware?[['quality','恒定质量 · CQ'],['bitrate','可变码率 · VBR'],['cbr','固定码率 · CBR']]:
      [['quality','恒定质量'],['bitrate','目标码率']];
    fill('rc',rc,o.bitrate?(hardware&&o.cbr?'cbr':'bitrate'):'quality');
    $('bitrate').value=o.bitrate||8000;
    $('gop').value=o.gop||'';
    $('profile').value=o.profile;
    const formats=[[8,'4:2:0 · 8 bit']];
    if(['h264','hevc','vp9','av1'].includes(c))formats.push([10,'4:2:0 · 10 bit']);
    fill('depth',pro?[[10,'4:2:2 · 10 bit']]:formats,o.depth);
    $('depth').disabled=$('depth').options.length===1;
    const ac=format==='webm'?'Opus':format==='avi'?'MP3':'AAC';
    const audio=pcm?[[192,'PCM · 24 bit']]:[96,128,160,192,256,320].map(v=>[v,ac+' · '+v+' kbps']);
    fill('audio',[...audio,[0,'静音']],o.audio);
    $('keep').checked=!!o.keep&&!target;$('keep').closest('.row').hidden=!!target;
    showQuality();updateStats()
  }
  function open(job=null){
    target=job;
    const s=job?.spec||current;
    const settings=target&&!s.export?initial:s;
    const o=settings.export||initial.export;
    $('exportTitle').textContent=job?'重新导出':'导出设置';
    $('applyExport').textContent=job?'加入队列':'应用';
    $('format').value=settings.format;
    $('nvenc').disabled=!devices.nvenc&&o.encoder!=='nvenc';
    setEncoder(o.encoder==='nvenc');
    codecList(settings.export?.codec||'native');
    const rate=fps(settings);
    fill('fps',[...rates.map(v=>[v,String(v)]),[0,'自定义']],rates.includes(rate)?rate:0);
    $('customFps').value=rate;
    $('motion').value=o.motion||'off';
    $('flowQuality').value=o.flow_quality||'medium';
    const usesHardware=o.encoder==='nvenc'||o.nvdec||['nvidia','amd'].includes(o.motion);
    $('cpuFallback').checked=!usesHardware||o.fallback!==false;
    $('nvdec').checked=!!canDecode()&&!!o.nvdec;
    setup(o);$('exportDialog').showModal()
  }
  function changeCodec(switched=false){
    const codec=$('codec').value;
    const defaultQuality=hardware?{h264:19,hevc:22,av1:24}:{h264:18,hevc:22,vp9:28,av1:28,mpeg4:3};
    const quality=!switched&&codec===previousCodec?num('quality'):defaultQuality[codec]??18;
    setup({quality,audio:num('audio'),keep:$('keep').checked,gop:num('gop'),depth:num('depth'),
      bitrate:$('rc').value==='quality'?0:num('bitrate'),cbr:$('rc').value==='cbr',profile:num('profile'),
      speed:switched?(hardware?3:2):num('speed')});
  }
  function changeEncoder(nv){
    if(nv===hardware)return;
    setEncoder(nv);codecList($('codec').value);changeCodec(true)
  }
  click('cpu',()=>changeEncoder(false));
  click('nvenc',()=>changeEncoder(true));
  $('format').onchange=()=>{codecList($('codec').value);changeCodec()};
  $('codec').onchange=()=>changeCodec();
  $('fps').onchange=()=>{updateStats();if(num('fps')===0)$('customFps').select()};
  $('customFps').oninput=updateStats;
  $('motion').onchange=$('nvdec').onchange=updateHardware;
  $('rc').onchange=showQuality;
  click('outputButton',()=>open());
  click('applyExport',async()=>{
    for(const el of all('#exportDialog input')){
      if(el.offsetWidth&&!el.reportValidity())return;
    }
    const codec=$('codec').value,format=$('format').value,pro=codec==='prores';
    const options=codec==='native'?null:{
      codec,encoder:hardware?'nvenc':'cpu',fps:Math.round(getRate()*1000),motion:$('motion').value,
      flow_quality:$('flowQuality').value,fallback:$('cpuFallback').checked,nvdec:$('nvdec').checked,
      quality:pro||$('rc').value!=='quality'?18:num('quality'),
      bitrate:!pro&&$('rc').value!=='quality'?num('bitrate'):0,cbr:hardware&&$('rc').value==='cbr',
      speed:num('speed'),gop:pro?0:num('gop'),depth:num('depth'),
      audio:num('audio'),profile:num('profile'),keep:$('keep').checked
    };
    if(target){
      $('applyExport').disabled=true;
      try{
        await invoke('reexport',{id:target.id,format,options});
        selected=0;tab(false);await refresh();$('jobs').scrollTop=0;
      }finally{$('applyExport').disabled=false}
    }else{
      load({format,export:options});duration();
    }
    $('exportDialog').close()
  });
  const result=j=>summary(j.actual_export?{...j.spec,export:j.actual_export}:j.spec)+(j.actual_export?' · 已回退':'');
  return {load,open,summary,result,description,fps,initial,settings:()=>current}
}
