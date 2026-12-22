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
 ['traces','Conformance traces','tests/behaviour/README.md']
];
const home=readFileSync('public/index.html','utf8');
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
 .replace(/<h2>(.*?)<\/h2>/g,(_,s)=>'<h2 id="'+s.replace(/<[^>]+>/g,'').toLowerCase().replace(/[^a-z0-9]+/g,'-').replace(/-$/,'')+'">'+s+'</h2>')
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
copyFileSync('../LICENSE','public/LICENSE.txt');
const folder='../tests/behaviour/vectors';
const files=readdirSync(folder).filter(f=>f.endsWith('.jsonl')).sort();
writeFileSync('public/vectors.zip',execFileSync('zip',['-Xq','-',...files],{cwd:folder,maxBuffer:8000000}));
console.log(files.length,'test vectors');
