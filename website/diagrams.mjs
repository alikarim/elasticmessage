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
// All around the middle: a left and a right side would look like an input and an output, and each one is tested to and from every other.
// Those that are translated are spread over all sides, for the same reason. Colour tells them apart.
const around={top:['HTTP','A2A','WebSocket','gRPC','SSE'],left:['Unix socket','MCP','stdio','SSH'],right:['CloudEvents','FTP','ACP','Webhook'],bottom:['MQTT','AG-UI','Kafka','NATS','AMQP (RabbitMQ)']};
const translated=['CloudEvents','gRPC','A2A','MCP','ACP','AG-UI'];
// These need a real server in Docker, so the tests of a pull request leave them out.
const manual=['NATS','AMQP (RabbitMQ)','Kafka'];
const all=Object.values(around).flat(),carried=all.filter(n=>!translated.includes(n));
if(new Set(all).size!==18||carried.length!==12) throw Error('The graph names '+all.length+' protocols');
{
 const h=632,CW=158,H=40,CX=W/2,CY=316,HW=124,HH=74,top=112,bottom=2*CY-top-H,out=[],lines=[];
 const chip=(name,x,y,side)=>{
  const dash=manual.includes(name),own=translated.includes(name),mx=x+CW/2,my=y+H/2;
  let d;
  if(side==='top'||side==='bottom'){
   const from=side==='top'?y+H:y,to=side==='top'?CY-HH:CY+HH,ex=CX+(mx-CX)*.24,b=(to-from)*.6;
   d=`M${mx} ${from}C${mx} ${from+b} ${ex.toFixed(1)} ${to-b} ${ex.toFixed(1)} ${to}`;
  }else{
   const from=side==='left'?x+CW:x,to=side==='left'?CX-HW:CX+HW,ey=CY+(my-CY)*.5,b=(to-from)*.55;
   d=`M${from} ${my}C${from+b} ${my} ${to-b} ${ey} ${to} ${ey}`;
  }
  lines.push(`<path d="${d}" fill="none" stroke="${ACCENT}" stroke-opacity=".55" stroke-width="1.6"${dash?' stroke-dasharray="5 4"':''}/>`);
  out.push(box(x,y,CW,H,{dash,fill:own?'#ffe3d6':'#fff',stroke:own?'#f3a486':'#cfcfce'}),text(mx,my+5.5,name,{weight:550,fill:own?'#842800':INK}));
 };
 const M=40,step=(W-2*M-CW)/4;
 around.top.forEach((n,i)=>chip(n,M+i*step,top,'top')); around.bottom.forEach((n,i)=>chip(n,M+i*step,bottom,'bottom'));
 around.left.forEach((n,i)=>chip(n,M,CY-H/2+(i-1.5)*62,'left')); around.right.forEach((n,i)=>chip(n,W-M-CW,CY-H/2+(i-1.5)*62,'right'));
 out.push(box(CX-HW,CY-HH,2*HW,2*HH,{fill:'#fff0e9',stroke:ACCENT,width:2,r:20}),mark(CX-23,CY-64,46),text(CX,CY+13,'Elastic Message',{size:22,weight:680,fill:'#842800'}),text(CX,CY+44,'em/0.2',{size:16,fill:'#842800',mono:true}));
 out.push(text(CX,48,'From any of the 18 to any other',{size:21,weight:650}),text(CX,75,'Tested in both directions, 306 pairs, always through the same EM message',{size:14.5,fill:MUTED}));
 const y=h-62,L=130,key=(x,s)=>text(x,y+4.5,s,{size:13.5,fill:MUTED,anchor:'start'});
 out.push(box(L,y-9,26,18,{r:5,fill:'#ffe3d6',stroke:'#f3a486'}),key(L+35,'Translated into its own fields'),box(L+262,y-9,26,18,{r:5,stroke:'#cfcfce'}),key(L+297,'Carries EM JSON'),`<path d="M${L+440} ${y}h30" stroke="${ACCENT}" stroke-width="1.8" stroke-dasharray="5 4"/>`,key(L+480,'Full run only, started by hand'),text(CX,h-24,'Not yet tested with another vendor’s program as sender or receiver',{size:13.5,weight:600,fill:MUTED}));
 file('protocols.svg',h,'Protocols and transports tested with Elastic Message','Any of the 18 can be the source or the destination. Translated into their own fields: '+translated.join(', ')+'. Carry EM JSON: '+carried.join(', ')+'. '+manual.join(', ')+' are tested in the full run, which is started by hand. Not yet tested with another vendor’s program as sender or receiver.',[...lines,...out]);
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
