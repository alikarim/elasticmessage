const stream=document.querySelector('#stream');
const reduced=matchMedia('(prefers-reduced-motion: reduce)');
let lines='';
for(let side of [1,-1]){
 lines+='<g transform="translate('+(side===1?0:1440)+' 0) scale('+side+' 1)">';
 for(let i=-17;i<=17;i++){
 const y=i/17;
 const d=`M -5 ${155+102*y} C 200 ${270+y*120} 330 ${105+y*150} 485 ${173+y*84} S 652 ${180+y*8} 720 180`;
 lines+=`<path d="${d}" stroke="#ff6628" stroke-width="1.15" opacity="${.19+(1-Math.abs(y))*.38}"/>`;
 if(i%6===0){
 const x=i===0?600:i<0?542:556;
 lines+=`<circle cx="${x}" cy="${i===0?184:i<0?157:208}" r="4" fill="#ff6529" stroke="white" stroke-width="1.5"/>`;
 }
 }
 lines+='</g>';
}
stream.innerHTML=lines;
const scenarios=[
 ['Ask & reply','An ask opens an obligation. The reply points back to the question with reply_to and shares its thread. Both messages have their own ID and sequence number.','ask','Does the parser accept empty input?','reply','Yes, it returns an empty tree.'],
 ['Task & decline','A task requests work that may change something. The receiver can close it with a structured decline. Here the work requires a person’s decision.','task','Add tests for whitespace-only input.','decline','needs_person'],
 ['Inform','An inform carries a note. Delivery is tracked, but it creates no obligation and requires no reply. Only the sender’s message is stored in this example.','inform','The parser tests are passing.','delivered','No reply required.']
];
const select=q=>document.querySelector(q);
const controls=[...document.querySelectorAll('.hero .controls button')];
const frames=scenarios.map((s,i)=>['01JFM3Q8Z4','01JFM3T1K9'].slice(0,i===2?1:2).map((id,j)=>({
 v:'em/0.2',id:'msg_'+id.slice(0,-1)+i,seq:412+10*i+3*j,thread:'thr_01JFM3Q70'+i,
 from:j?'agent-b':'agent-a',to:[j?'agent-a':'agent-b'],kind:s[2+2*j],
 ...(j?{reply_to:'msg_01JFM3Q8Z'+i}:{}),hops:j,created_at:j?'2026-12-21T10:16:12Z':'2026-12-21T10:15:00Z',
 parts:[i===1&&j?{type:'data',data:{reason:s[5]}}:{type:'text',text:s[3+j*2]}]
})));
function scenario(i){
 const data=scenarios[i];
 select("#scenario").value=String(i);
 controls.forEach((btn,k)=>btn.setAttribute('aria-pressed',i===k));
 document.querySelectorAll('.terminal').forEach((card,k)=>{
  card.querySelector('.msg span').textContent=data[2+2*k];
  card.querySelector('.body').textContent=data[3+2*k];
  card.querySelector('.command').textContent=frames[i][k]?'seq '+frames[i][k].seq+' · '+frames[i][k].id:'delivery · injected';
  card.querySelector('.msg b').textContent=k?(i===2?'✓':'↙'):'↗';
  if(!reduced.matches)card.animate([{opacity:.55,transform:'translateY(4px)'},{opacity:1,transform:'none'}],{duration:240});
 });
 select('#exTitle').textContent=data[0];
 select('#exText').textContent=data[1];
 select('#announcement').textContent=data.slice(2).join('. ');
 const kinds=select('#kinds');
 kinds.replaceChildren();
 frames[i].forEach(frame=>{
  const btn=document.createElement('button');
  btn.textContent=frame.kind;
  btn.onclick=()=>{
   for(const b of kinds.children)b.setAttribute('aria-pressed',b===btn);
   select('#json').textContent=JSON.stringify(frame,null,2);
   select('#copy').textContent='Copy';
  };
  kinds.append(btn);
 });
 kinds.firstChild.click();
}
controls.forEach((btn,i)=>btn.onclick=()=>scenario(i));
select("#scenario").onchange=e=>scenario(Number(e.target.value));
scenario(0);
select('#copy').onclick=async e=>{
 const btn=e.currentTarget;
 try{await navigator.clipboard.writeText(select('#json').textContent);btn.textContent='Copied'}
 catch{const range=new Range();range.selectNodeContents(select('#json'));getSelection().removeAllRanges();getSelection().addRange(range);btn.textContent='Selected'}
 setTimeout(()=>btn.textContent='Copy',1600);
};

// Describe test routes locally. No messages leave the browser.
const source=select('#source'),destination=select('#destination');
const nativeFormats=new Set();
for(const [id,title] of [['translated','Native translation'],['carriers','EM JSON carriers']]){
 const group=document.createElement('optgroup');
 group.label=title;
 for(const item of document.querySelectorAll('#'+id+' li')){
  const name=item.textContent;
  if(id==='translated')nativeFormats.add(name);
  group.append(new Option(name,name));
 }
 source.append(group);
 destination.append(group.cloneNode(true));
}
function describeRoute(){
 const a=source.value,b=destination.value;
 for(const box of [source,destination]){
  for(const option of box.options)option.disabled=option.value===(box===source?b:a);
 }
 const from=nativeFormats.has(a)?'Decode '+a+' fields into an EM message':'Read EM JSON from '+a;
 const to=nativeFormats.has(b)?'map its fields into '+b:'send EM JSON over '+b;
 const note=[a,b].includes('A2A')?' A2A refuses local file paths.':'';
 select('#explanation').textContent=from+', then '+to+'. Compare the original and recovered EM hashes.'+note;
}
source.value='MCP';
destination.value='Kafka';
source.onchange=destination.onchange=describeRoute;
select('#swap').onclick=()=>{
 [source.value,destination.value]=[destination.value,source.value];
 describeRoute();
};
describeRoute();
select('#route').hidden=false;
