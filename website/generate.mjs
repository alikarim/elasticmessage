import {marked} from 'marked';
import {readFileSync,writeFileSync,copyFileSync,readdirSync} from 'node:fs';
import {execFileSync} from 'node:child_process';
import {resolve,dirname,relative} from 'node:path';
import {fileURLToPath} from 'node:url';
process.chdir(fileURLToPath(new URL('.',import.meta.url)));
const docs=[
 ['implement','Implement it','specs/14-implementing.md'],
 ['protocol','Message format','specs/02-protocol.md'],
 ['delivery','Delivery & obligations','specs/03-delivery-and-obligations.md'],
 ['guarantees','Guarantees','specs/11-guarantees.md'],
 ['broker','Broker behavior','specs/12-broker.md'],
 ['security','Security','specs/04-security.md'],
 ['versions','Versions','specs/15-versioning.md'],
 ['coverage','Conformance coverage','tests/coverage/REPORT.md'],
 ['conform','Test your program','tests/conform/README.md'],
 ['traces','Conformance traces','tests/behaviour/README.md'],
 ['messages','Message cases','tests/messages/README.md']
];
// The figures on the first page come from the last measurement too.
const coverage=JSON.parse(readFileSync('../tests/coverage/report.json','utf8'));
const rows=Object.entries(coverage.summary).map(([area,v])=>[area,v.requirements-v.later,v.verified,v.portable]);
rows.push(['All',...[1,2,3].map(i=>rows.reduce((n,r)=>n+r[i],0))]);
const pct=(k,n)=>(100*k/n).toFixed(1).replace('100.0','100')+' %';
const table='<table class="figures"><thead><tr><th>Area</th><th>Requirements</th><th>Reference</th><th>Portable</th></tr></thead><tbody>'+rows.map(([area,n,ok,any])=>`<tr><td>${area}</td><td>${n}</td><td>${pct(ok,n)}</td><td>${pct(any,n)}</td></tr>`).join('')+'</tbody></table><p class="small">Verified by tests that pass, and fail when the rule is taken out. <strong>Reference:</strong> for our own broker. <strong>Portable:</strong> with tests that any implementation can run. <a href="coverage.html">Every requirement and its tests →</a></p>';
const home=readFileSync('public/index.html','utf8').replace(/<!--coverage-->[^]*<!--\/coverage-->/,()=>'<!--coverage-->'+table+'<!--/coverage-->');
writeFileSync('public/index.html',home);
const start=home.slice(0,home.indexOf('<main')).replace('<script defer src="site.js"></script>','').replaceAll('href="#','href="index.html#');
const end=home.slice(home.indexOf('<footer')).replace('href="#top"','href="index.html"');
for(const [page,title,file] of docs){
 const nav=docs.map(([key,name])=>`<a href="${key}.html" class="${page===key?'current':''}">${name}</a>`).join('');
 const body=marked.parse(readFileSync('../'+file,'utf8').replace(/^# \d+\. /,'# ')
 // In the repository a page is known by its number; here by its name.
 .replace(/\[\d\d\]\(([^)#]*)/g,(_,path)=>{
  const loc=relative(resolve('..'),resolve('..',dirname(file),path));
  return '['+(docs.find(d=>d[2]===loc)?.[1]??readFileSync('../'+loc,'utf8').match(/^# (?:\d+\. )?(.*)/)[1])+']('+path;
 }))
 .replace(/<h([23])>(.*?)<\/h\1>/g,(_,n,s)=>'<h'+n+' id="'+s.replace(/<[^>]+>/g,'').replace(/&[^;]+;/g,'').toLowerCase().replace(/[^\w\- ]/g,'').replaceAll(' ','-')+'">'+s+'</h'+n+'>') // the same names as on GitHub
 .replace(/href="(?!https?:|#)([^"]+)"/g,(_,url)=>{
 const [path,hash]=url.split('#');
 const loc=relative(resolve('..'),resolve('..',dirname(file),path));
 const ref=docs.find(d=>d[2]===loc);
 const target=ref?ref[0]+'.html':loc==='schemas/message.schema.json'||loc==='schemas'?'message.schema.json':'https://github.com/alikarim/elasticmessage/blob/main/'+loc;
 return 'href="'+target+(hash?'#'+hash:'')+'"';
 });
 writeFileSync('public/'+page+'.html',start.replace(/<title>.*?<\/title>/,'<title>'+title+' — Elastic Message</title>')+`<main class="wrap manual" id="top"><aside class="chapters"><div class="label">EM / 0.2</div>${nav}<a href="message.schema.json">JSON Schema ↗</a><a href="vectors.zip" download>Test vectors ↓</a></aside><article class="reader">${body}</article></main>`+end);
}
copyFileSync('../schemas/message.schema.json','public/message.schema.json');
execFileSync('python3',['../tests/conform/build.py','public/em-conform']);
copyFileSync('../LICENSE','public/LICENSE.txt');
copyFileSync('../tests/coverage/report.json','public/coverage.json');
copyFileSync('../tests/messages/cases.jsonl','public/messages.jsonl');
const folder='../tests/behaviour/vectors';
const files=readdirSync(folder).filter(f=>f.endsWith('.jsonl')).sort();
writeFileSync('public/vectors.zip',execFileSync('zip',['-Xq','-',...files],{cwd:folder,maxBuffer:8000000}));
console.log(files.length,'test vectors');
