// Sample data shared by every mockup, so the four directions differ only in design.
const TABS=[['Processes','\uECAA'],['Performance','\uE9D9'],['App history','\uE81C'],['Startup','\uE945'],['Users','\uE716'],['Details','\uE8FD'],['Services','\uEA86']];
// name, glyph, tile colour, kind, pid, child count, cpu %, mem MB, disk MB/s, net Mbps, gpu %, user, exe
const P=[
['Blender','\uF158','#c8622a','app',18244,1,21.4,3120,0,0,38,'dev','blender.exe'],
['Microsoft Edge','\uE774','#1d7fb8','app',9120,24,6.8,1842,.4,3.2,4.1,'dev','msedge.exe'],
['Visual Studio Code','\uE943','#2b6cb8','app',14872,16,4.2,1316,.2,.1,1.2,'dev','Code.exe'],
['Spotify','\uE8D6','#2c8a4b','app',11036,6,.9,312,.1,.6,.3,'dev','Spotify.exe'],
['File Explorer','\uE8B7','#b98a1e','app',6204,1,.6,188,.1,0,.1,'dev','explorer.exe'],
['Windows Terminal','\uE756','#4a5058','app',12980,4,.3,124,0,0,.2,'dev','WindowsTerminal.exe'],
['Antimalware Service Executable','\uEA18','#3f6f9e','bg',4312,1,5.1,264,3.8,0,0,'SYSTEM','MsMpEng.exe'],
['rust-analyzer','\uE90F','#8a5a3c','bg',15520,2,3.4,1480,.1,0,0,'dev','rust-analyzer.exe'],
['Virtual Machine Worker (WSL)','\uE977','#6b6f9c','bg',7788,1,2.6,2210,.2,0,0,'SYSTEM','vmwp.exe'],
['Desktop Window Manager','\uE7F4','#5d7280','bg',1604,1,1.8,142,0,0,3.6,'DWM-1','dwm.exe'],
['Windows Search Indexer','\uE721','#5d7280','bg',5940,3,1.2,96,1.6,0,0,'SYSTEM','SearchIndexer.exe'],
['System','\uE770','#5d7280','bg',4,1,.9,.1,.6,.1,.2,'SYSTEM','ntoskrnl.exe'],
['Audio Device Graph Isolation','\uE767','#5d7280','bg',8416,1,.4,22,0,0,0,'LOCAL SERVICE','audiodg.exe'],
['Service Host: Windows Update','\uE713','#7a7f86','bg',2288,1,.3,48,.9,2.1,0,'SYSTEM','svchost.exe'],
['OneDrive','\uE753','#2f78bd','bg',10212,1,.2,118,.1,.2,0,'dev','OneDrive.exe'],
['NVIDIA Container','\uE950','#5f8a2e','bg',3396,2,.1,64,0,0,.1,'SYSTEM','nvcontainer.exe'],
['PowerToys','\uE90F','#8b4a86','bg',9904,5,.1,86,0,0,0,'dev','PowerToys.exe'],
['Start','\uE80F','#5d7280','bg',7012,1,0,62,0,0,0,'dev','StartMenuExperienceHost.exe'],
['Text Input Host','\uE765','#5d7280','bg',8240,1,0,41,0,0,0,'dev','TextInputHost.exe'],
['Shell Infrastructure Host','\uE737','#5d7280','bg',6012,1,0,31,0,0,0,'dev','sihost.exe'],
['Runtime Broker','\uE713','#7a7f86','bg',7436,4,0,28,0,0,0,'dev','RuntimeBroker.exe'],
['Local Security Authority','\uE72E','#7a7f86','bg',1012,1,0,24,0,0,0,'SYSTEM','lsass.exe'],
['Service Host: DNS Client','\uE713','#7a7f86','bg',2416,1,0,12,0,0,0,'NETWORK SERVICE','svchost.exe'],
['Print Spooler','\uE749','#7a7f86','bg',3820,1,0,11,0,0,0,'SYSTEM','spoolsv.exe'],
].map(a=>Object.fromEntries('name,g,col,kind,pid,n,cpu,mem,disk,net,gpu,user,exe'.split(',').map((k,i)=>[k,a[i]])));
const TOTAL={cpu:52,memPct:58,memGB:18.6,memAll:32,disk:8.1,net:6.3,gpu:48,procs:214,threads:3106,handles:98412};
// deterministic noise
function rng(s){return()=>((s=Math.imul(s^s>>>15,2246822507)+0x9e3779b9|0)>>>0)/4294967296}
// smooth history of n samples around v that lands exactly on v
function hist(v,n,seed,amp=.35){const r=rng(seed*7919+17);let x=0,o=[];for(let i=0;i<n;i++){x=x*.8+(r()-.5)*amp;o.push(v*(1+x)+(r()>.965?v*.35*r():0))}
 const d=v-o[n-1];return o.map((y,i)=>Math.max(0,y+d*(i/(n-1))))}
const mem=m=>m>=1024?(m/1024).toFixed(1)+' GB':m<1?'0.1 MB':Math.round(m)+' MB';
const path=(a,w,h,max)=>a.map((v,i)=>(i?'L':'M')+(i*w/(a.length-1)).toFixed(1)+' '+(h-Math.min(1,v/max)*h).toFixed(1)).join('');
const area=(a,w,h,max)=>path(a,w,h,max)+`L${w} ${h}L0 ${h}Z`;
const $=s=>document.querySelector(s);
const tile=(p,s=16)=>`<i class="ic" style="width:${s}px;height:${s}px;background:${p.col};font-size:${s*.66}px">${p.g}</i>`;
const CAP='<div class="cap"><b>\uE921</b><b>\uE922</b><b>\uE8BB</b></div>';
