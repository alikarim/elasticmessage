import {marked} from 'marked';
import {readFileSync,writeFileSync,copyFileSync,readdirSync} from 'node:fs';
import {execFileSync} from 'node:child_process';
import {resolve,dirname,relative} from 'node:path';
import {fileURLToPath} from 'node:url';
process.chdir(fileURLToPath(new URL('.',import.meta.url)));
const docs=[
 ['status','Implementation status','STATUS.md','See what is specified, built, tested, and still missing in the Elastic Message developer preview.'],
 ['implement','Implement it','specs/14-implementing.md','Build a message reader, adapter, client, or broker and check your first exchange.'],
 ['protocol','Message format','specs/02-protocol.md','Inspect the EM envelope, message kinds, parts, identifiers, and broker calls.'],
 ['delivery','Delivery & obligations','specs/03-delivery-and-obligations.md','Follow delivery, acknowledgment, outstanding replies, and recovery after an interruption.'],
 ['guarantees','Guarantees','specs/11-guarantees.md','Understand what the broker guarantees and where external actions require human judgment.'],
 ['broker','Broker behavior','specs/12-broker.md','Implement broker calls and state transitions consistently across programs.'],
 ['security','Security','specs/04-security.md','Review the trust model, permissions, and limits of local agent identity.'],
 ['versions','Versions','specs/15-versioning.md','Check version compatibility and how a change becomes part of the protocol.'],
 ['interop','Interoperability tests','specs/10-conformance.md','Explore the 16 tested formats and transports and what a matching message hash establishes.'],
 ['coverage','Conformance coverage','tests/coverage/REPORT.md','Compare reference and portable test coverage for each protocol requirement.'],
 ['conform','Test your program','tests/conform/README.md','Run em-conform against a broker and interpret the results.'],
 ['traces','Conformance traces','tests/behaviour/README.md','Replay the shared broker traces to check behavior across implementations.'],
 ['messages','Message cases','tests/messages/README.md','Validate message parsing and rejection against the shared examples.']
];
const origin='https://elasticmessage.com';
const pages=['',...docs.map(([page])=>page)];
function metadata(page,title,description){
 const url=origin+'/'+page;
 const name=title.replaceAll('&','&amp;');
 return `<title>${name}</title>
<meta name="description" content="${description}">
<link rel="canonical" href="${url}">
<meta property="og:type" content="website">
<meta property="og:url" content="${url}">
<meta property="og:title" content="${name}">
<meta property="og:description" content="${description}">
<meta property="og:image" content="${origin}/preview.png">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta property="og:image:alt" content="Two participants exchange an ask and a reply through Elastic Message.">
<meta name="twitter:card" content="summary_large_image">`;
}
// Only the reviewed static files belong in the upload directory.
const assets=['404.html','Inter-LICENSE.txt','LICENSE.txt','_headers','coverage.json','em-conform',
 'inter.woff2','mark.svg','message.schema.json','messages.jsonl','preview.png','robots.txt','site.css','site.js','sitemap.xml','vectors.zip'];
function checkPublicFiles(complete){
const expected=new Set([...assets,...pages.map(page=>(page||'index')+'.html')]);
for(const entry of readdirSync('public',{withFileTypes:true})){
 if(!entry.isFile() || !expected.delete(entry.name)) throw Error('Unexpected public entry: '+entry.name);
}
if(complete && expected.size) throw Error('Missing public files: '+[...expected].join(', '));
}
checkPublicFiles(false);
writeFileSync('public/sitemap.xml',`<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
${pages.map(page=>'  <url><loc>'+origin+'/'+page+'</loc></url>').join('\n')}
</urlset>
`);
// The figures on the first page come from the last measurement too.
const coverage=JSON.parse(readFileSync('../tests/coverage/report.json','utf8'));
const rows=Object.entries(coverage.summary).map(([area,v])=>[area,v.requirements-v.later,v.verified,v.portable]);
rows.push(['All',...[1,2,3].map(i=>rows.reduce((n,r)=>n+r[i],0))]);
// The status page is written by hand. Its figures have to be those of the last measurement.
{
 const status=readFileSync('../STATUS.md','utf8'), [,n,ok,any]=rows.at(-1), id=rows.find(r=>r[0]==='Identity and authority'), later=Object.values(coverage.summary).reduce((s,v)=>s+v.later,0);
 for(const said of [`| Reference | ${ok} of ${n} |`,`| Portable | ${any} of ${n} |`,`| ${ok} of ${n} requirements are verified |`,`| ${any} of ${n} requirements |`,`**${ok} of ${n} requirements are verified.`,`has ${id[2]} of ${id[1]} for the reference and ${id[3]} of ${id[1]} portable`,`Another ${later} requirements`]) if(!status.includes(said)) throw Error('STATUS.md does not say: '+said);
 const open=['behavioural','reviewed','failing','tested','untested'].map(k=>Object.values(coverage.summary).reduce((s,v)=>s+v[k],0));
 if(open.join()!=='2,1,0,0,0') throw Error('STATUS.md describes other open requirements than '+open);
}
const pct=(k,n)=>(100*k/n).toFixed(1).replace('100.0','100')+' %';
const table='<table class="figures"><thead><tr><th>Area</th><th>Requirements</th><th>Reference</th><th>Portable</th></tr></thead><tbody>'+rows.map(([area,n,ok,any])=>`<tr><td>${area}</td><td>${n}</td><td>${pct(ok,n)}</td><td>${pct(any,n)}</td></tr>`).join('')+'</tbody></table><p class="small">Verified by tests that pass, and fail when the rule is taken out. <strong>Reference:</strong> for our own broker. <strong>Portable:</strong> with tests that any implementation can run. <a href="coverage.html">Every requirement and its tests →</a></p>';
const homeMetadata=metadata('','Elastic Message — An open messaging protocol','Track outstanding requests and recover after interruptions. Explore the open protocol, local broker, and conformance tests for agents and applications.');
const home=readFileSync('public/index.html','utf8').replace(/<!--metadata-->[^]*<!--\/metadata-->/,'<!--metadata-->'+homeMetadata+'<!--/metadata-->').replace(/<!--coverage-->[^]*<!--\/coverage-->/,()=>'<!--coverage-->'+table+'<!--/coverage-->');
writeFileSync('public/index.html',home);
const start=home.slice(0,home.indexOf('<main')).replace('<script defer src="site.js"></script>','').replaceAll('href="#','href="index.html#');
const end=home.slice(home.indexOf('<footer')).replace('href="#top"','href="index.html"');
for(const [page,title,file,description] of docs){
 const nav=docs.map(([key,name])=>`<a href="${key}.html" class="${page===key?'current':''}">${name}</a>`).join('');
 const body=marked.parse(readFileSync('../'+file,'utf8').replace(/^# \d+\. /,'# ')
 .replace(/^# Conformance$/m, page==='interop'?'# '+title:'$&')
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
 writeFileSync('public/'+page+'.html',start.replace(homeMetadata,metadata(page,title+' — Elastic Message',description))+`<main class="wrap manual" id="top"><aside class="chapters"><div class="label">EM / 0.2</div>${nav}<a href="message.schema.json">JSON Schema ↗</a><a href="vectors.zip" download>Test vectors ↓</a></aside><article class="reader">${body}</article></main>`+end);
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
checkPublicFiles(true);
