// Draws the two diagrams of the README and the homepage: node diagrams.mjs
// No library and no web font, so that GitHub shows them as they are.
import {writeFileSync} from 'node:fs';
const W=960,ACCENT='#ee5624',INK='#181818',MUTED='#5c5d61',RULE='#d9d9d8';
const esc=s=>s.replaceAll('&','&amp;').replaceAll('<','&lt;');
const text=(x,y,s,o={})=>`<text x="${x}" y="${y}" font-size="${o.size??16}" font-weight="${o.weight??400}" fill="${o.fill??INK}" text-anchor="${o.anchor??'middle'}"${o.mono?' font-family="SFMono-Regular,Consolas,\'Liberation Mono\',monospace"':''}>${esc(s)}</text>`;
const box=(x,y,w,h,o={})=>`<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${o.r??10}" fill="${o.fill??'#fff'}" stroke="${o.stroke??RULE}" stroke-width="${o.width??1.25}"${o.dash?' stroke-dasharray="5 4"':''}/>`;
const mark=(x,y,size)=>`<g transform="translate(${x} ${y}) scale(${size/64})"><path d="M38 19H21a12 12 0 0 0 0 24h4M26 45h17a12 12 0 0 0 0-24h-4M22 32h20" fill="none" stroke="#ff5928" stroke-width="7" stroke-linecap="round" transform="rotate(-36 32 32)"/></g>`;
const file=(name,h,title,desc,body)=>writeFileSync(new URL('public/'+name,import.meta.url),`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${h}" width="${W}" height="${h}" role="img" aria-labelledby="t d" font-family="Inter,-apple-system,BlinkMacSystemFont,'Segoe UI',Helvetica,Arial,sans-serif">
<title id="t">${esc(title)}</title>
<desc id="d">${esc(desc)}</desc>
${box(.75,.75,W-1.5,h-1.5,{fill:'#fcfcfb',r:18})}
${body.join('\n')}
</svg>
`);

// ---- protocols
// The three with `manual` need a real server in Docker, so the tests of a pull request leave them out.
const translated=[['Events and calls',['CloudEvents','gRPC']],['Agents and tools',['A2A','MCP','ACP','AG-UI']]];
const carried=[['Local',['Unix socket','stdio']],['Web',['HTTP','SSE','WebSocket','Webhook']],['Message brokers',['MQTT','NATS','AMQP (RabbitMQ)','Kafka']]];
const manual=['NATS','AMQP (RabbitMQ)','Kafka'];
{
 const top=104,H=36,GAP=8,LABEL=26,BETWEEN=16,CW=190,CX=W/2,bodyH=10*H+7*GAP+3*LABEL+2*BETWEEN,cy=top+bodyH/2,h=top+bodyH+74,out=[],lines=[];
 const column=(groups,x,left)=>{
  const n=groups.reduce((k,g)=>k+g[1].length,0),free=bodyH-n*H-groups.length*LABEL-(groups.length-1)*BETWEEN,gap=left?Math.min(20,free/(n-groups.length)):GAP;
  let y=top+(bodyH-(n*H+(n-groups.length)*gap+groups.length*LABEL+(groups.length-1)*BETWEEN))/2;
  for(const [name,items] of groups){
   out.push(text(x,y+14,name,{size:13,weight:600,fill:MUTED,anchor:'start'})); y+=LABEL;
   items.forEach((s,i)=>{
    const dash=manual.includes(s),m=y+H/2,from=left?x+CW:x,to=left?CX-104:CX+104,bend=(to-from)*.55,end=cy+(m-cy)*.17;
    lines.push(`<path d="M${from} ${m}C${from+bend} ${m} ${to-bend} ${end.toFixed(1)} ${to} ${end.toFixed(1)}" fill="none" stroke="${ACCENT}" stroke-opacity=".55" stroke-width="1.6"${dash?' stroke-dasharray="5 4"':''}/>`);
    out.push(box(x,y,CW,H,{dash}),text(x+CW/2,m+5.5,s,{weight:550})); y+=H+(i<items.length-1?gap:0);
   });
   y+=BETWEEN;
  }
 };
 const L=44,Rx=W-44-CW;
 out.push(text(L,46,'Translated',{size:20,weight:650,anchor:'start'}),text(L,69,'into the protocol’s own fields',{size:14,fill:MUTED,anchor:'start'}));
 out.push(text(Rx,46,'Carried',{size:20,weight:650,anchor:'start'}),text(Rx,69,'as EM JSON, unchanged',{size:14,fill:MUTED,anchor:'start'}));
 column(translated,L,true); column(carried,Rx,false);
 out.push(box(CX-104,cy-68,208,136,{fill:'#fff0e9',stroke:ACCENT,width:2,r:18}),mark(CX-21,cy-58,42),text(CX,cy+14,'Elastic Message',{size:20,weight:680,fill:'#842800'}),text(CX,cy+42,'em/0.2',{size:15,fill:'#842800',mono:true}));
 out.push(`<path d="M44 ${h-34}h30" stroke="${ACCENT}" stroke-width="1.8"/>`,text(84,h-29,'Tested with every change',{size:13.5,fill:MUTED,anchor:'start'}),`<path d="M274 ${h-34}h30" stroke="${ACCENT}" stroke-width="1.8" stroke-dasharray="5 4"/>`,text(314,h-29,'Tested in the full run, started by hand',{size:13.5,fill:MUTED,anchor:'start'}),text(W-44,h-29,'Both ends use this project’s code',{size:13.5,fill:MUTED,anchor:'end'}));
 file('protocols.svg',h,'Protocols and transports tested with Elastic Message','Six protocols are translated into their own fields: '+translated.flatMap(g=>g[1]).join(', ')+'. Ten carry EM JSON unchanged: '+carried.flatMap(g=>g[1]).join(', ')+'. '+manual.join(', ')+' are tested in the full run, which is started by hand.',[...lines,...out]);
}

// ---- architecture
{
 const h=430,out=[],arrow=(x,y1,y2)=>`<path d="M${x} ${y1+3}V${y2-3}M${x-5} ${y1+9}l5-6 5 6M${x-5} ${y2-9}l5 6 5-6" fill="none" stroke="${MUTED}" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>`;
 const part=(x,name,sub)=>out.push(box(x,36,410,78,{r:14}),text(x+205,70,name,{size:19,weight:650}),text(x+205,95,sub,{size:14.5,fill:MUTED}));
 part(50,'Client applications','CLI · IDE · Dashboard'); part(500,'Adapters','Services · Tools · Agents');
 out.push(arrow(255,114,158),arrow(705,114,158),box(50,158,860,64,{fill:'#fff0e9',stroke:ACCENT,width:2,r:14}),mark(332,173,34),text(378,196.5,'Elastic Message',{size:19,weight:680,fill:'#842800',anchor:'start'}),text(540,196,'em/0.2',{size:15,fill:'#842800',mono:true,anchor:'start'}));
 out.push(arrow(480,222,266),box(270,266,420,60,{r:14}),text(480,291,'Broker',{size:19,weight:650}),text(480,312,'keeps the rules and tracks who owes a reply',{size:13.5,fill:MUTED}));
 out.push(arrow(480,326,362),box(270,362,420,40,{r:14}),text(480,388,'Storage',{size:17,weight:600}));
 file('architecture.svg',h,'Architecture of Elastic Message','Client applications and adapters each speak em/0.2 directly to the broker. The broker keeps the state in its storage.',out);
}
