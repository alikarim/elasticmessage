import {marked} from 'marked';
import {readFileSync,writeFileSync,copyFileSync,readdirSync} from 'node:fs';
import {createHash} from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {resolve,dirname,relative} from 'node:path';
import {fileURLToPath} from 'node:url';
import './diagrams.mjs';
process.chdir(fileURLToPath(new URL('.',import.meta.url)));
// The build does not draw preview.png. If its source has changed since the picture was made, it has to be made again.
if(createHash('sha256').update(readFileSync('preview.html')).digest('hex')!==readFileSync('preview.sha256','utf8').trim())
 throw Error('preview.html has changed: make public/preview.png again and store the new hash, as website/README.md says');
const sections=[
 ['Start here',[
   ['questions','Common questions','specs/16-questions.md','What Elastic Message is for, when it is too much, how it compares, and what has been measured.'],
   ['implement','Implement it','specs/14-implementing.md','Build a message reader, adapter, client, or broker and check your first exchange.']
 ]],
 ['Protocol specification',[
   ['architecture','Architecture','specs/01-architecture.md','See what the protocol defines, the server enforces and the client controls.'],
   ['protocol','Message format','specs/02-protocol.md','Inspect the EM envelope, message kinds, parts, identifiers, and broker calls.'],
   ['delivery','Delivery & obligations','specs/03-delivery-and-obligations.md','Follow delivery, acknowledgment, outstanding replies, and recovery after an interruption.'],
   ['guarantees','Guarantees','specs/11-guarantees.md','Understand what the broker guarantees and where external actions require human judgment.'],
   ['broker','Broker behavior','specs/12-broker.md','Implement broker calls and state transitions consistently across programs.'],
   ['versions','Versions','specs/15-versioning.md','Check version compatibility and how a change becomes part of the protocol.'],
   ['interop','Interoperability tests','specs/10-conformance.md','Explore the 18 tested formats and transports and what a matching message hash establishes.']
 ]],
 ['Reference local server',[
   ['security','Security','specs/04-security.md','Review the trust model, permissions, and limits of local agent identity.'],
   ['interfaces','Commands and tools','specs/05-interfaces.md','Launch agents, set brief limits and use the messaging tools.'],
   ['clients','Client participants','specs/client-participants.md','Pair a local process, send under its own name and read replies in history.'],
   ['observers','Local observers','specs/local-observers.md','Watch for broker changes and look up optional routes for offline participants.']
 ]],
 ['Tests and coverage',[
   ['coverage','Conformance coverage','tests/coverage/REPORT.md','Compare reference and portable test coverage for each protocol requirement.'],
   ['conform','Test your program','tests/conform/README.md','Run em-conform against a broker and interpret the results.'],
   ['traces','Conformance traces','tests/behaviour/README.md','Replay the shared broker traces to check behavior across implementations.'],
   ['messages','Message cases','tests/messages/README.md','Validate message parsing and rejection against the shared examples.']
 ]]
];
const docs=sections.flatMap(([,entries])=>entries);
// Check destinations before converting repository-relative links to site URLs.
marked.use({walkTokens(token){
 if(token.type==='html' && !/^<br *\/?>(?:\s*)$/i.test(token.raw)) throw Error('Use Markdown instead of raw HTML: '+token.raw.slice(0,60));
 if(token.type!=='link' && token.type!=='image') return;
 const href=token.href;
 // Permit relative paths, fragments and explicit HTTPS URLs. Reject encoded
 // scheme delimiters and browser-normalized network paths.
 if(href!==href.trim() || /[\x00-\x1f\x7f\\]|^\/\/|&(?:#|[a-z]+;)/i.test(href)
    || (/^[^/?#]*:/.test(href) && !href.startsWith('https://'))){
  throw Error('Unsupported link destination: '+href);
 }
 if(href.startsWith('https://')) new URL(href);
}});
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
 'architecture.svg','demo.mp4','demo.png','inter.woff2','llms.txt','mark.svg','message.schema.json','messages.jsonl','preview.png','protocols.svg','robots.txt','site.css','site.js','sitemap.xml','vectors.zip'];
function checkPublicFiles(complete){
const expected=new Set([...assets,...pages.map(page=>(page||'index')+'.html'),'.well-known/security.txt']);
for(const entry of readdirSync('public',{withFileTypes:true})){
 if(entry.name==='.well-known' && entry.isDirectory()){
  for(const child of readdirSync('public/.well-known',{withFileTypes:true})){
   if(!child.isFile() || !expected.delete('.well-known/'+child.name)) throw Error('Unexpected .well-known entry: '+child.name);
  }
 }else if(!entry.isFile() || !expected.delete(entry.name)) throw Error('Unexpected public entry: '+entry.name);
}
if(complete && expected.size) throw Error('Missing public files: '+[...expected].join(', '));
}
checkPublicFiles(false);
writeFileSync('public/sitemap.xml',`<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
${pages.map(page=>'  <url><loc>'+origin+'/'+page+'</loc></url>').join('\n')}
</urlset>
`);
// An index for programs that read websites. They get the Markdown of each page and not the finished page.
const raw='https://raw.githubusercontent.com/alikarim/elasticmessage/main/';
const entry=([name,file,text])=>`- [${name}](${raw+file}): ${text}`;
writeFileSync('public/llms.txt',readFileSync('llms.md','utf8').trimEnd()+`

## Start here

${[['Readme','README.md','The problem, the core ideas, and what works today.'],['Try it','crates/README.md','Build the program, start two agents, and let them talk.'],['Programs that use MCP servers','specs/adapters/mcp.md','How to connect one, and its limits.'],['Adapters','specs/adapters/README.md','Which coding agents are supported, and how.']].map(entry).join('\n')}

${sections.map(([heading,entries])=>'## '+(heading==='Start here'?'Overview':heading)+'\n\n'+entries.map(([,name,file,text])=>entry([name,file,text])).join('\n')).join('\n\n')}

## Optional

- [Message schema](${origin}/message.schema.json): JSON Schema of a message.
${[['Ecosystem','ECOSYSTEM.md','Brokers, adapters and applications that speak the protocol.'],['100 trials','probes/COMPARISON.md','Agents with and without Elastic Message, interrupted on purpose, made with em/0.2.'],['Open questions','specs/09-open-questions.md','What is not decided or not known.']].map(entry).join('\n')}
`);
// The figures on the first page come from the last measurement too.
const coverage=JSON.parse(readFileSync('../tests/coverage/report.json','utf8'));
const rows=Object.entries(coverage.summary).map(([area,v])=>[area,v.requirements-v.later,v.verified,v.portable]);
rows.push(['All',...[1,2,3].map(i=>rows.reduce((n,r)=>n+r[i],0))]);
const pct=(k,n)=>(100*k/n).toFixed(1).replace('100.0','100')+' %';
const table='<table class="figures"><thead><tr><th>Area</th><th>Requirements</th><th>Reference</th><th>Portable</th></tr></thead><tbody>'+rows.map(([area,n,ok,any])=>`<tr><td>${area}</td><td>${n}</td><td>${pct(ok,n)}</td><td>${pct(any,n)}</td></tr>`).join('')+'</tbody></table><p class="small">Verified by tests that pass, and fail when the rule is taken out. <strong>Reference:</strong> for our own broker. <strong>Portable:</strong> with tests that any implementation can run. <a href="coverage.html">Every requirement and its tests →</a></p>';
const homeMetadata=metadata('','Elastic Message — An open messaging protocol','An open protocol for reliable communication between independent systems. It tracks who owes a reply and defines what happens after an interruption.');
const home=readFileSync('public/index.html','utf8').replace(/\?v=\w{8}\"/g,'\"').replace(/<!--metadata-->[^]*<!--\/metadata-->/,'<!--metadata-->'+homeMetadata+'<!--/metadata-->').replace(/<!--coverage-->[^]*<!--\/coverage-->/,()=>'<!--coverage-->'+table+'<!--/coverage-->');
writeFileSync('public/index.html',home);
const start=home.slice(0,home.indexOf('<main')).replace('<script defer src="site.js"></script>','').replaceAll('href="#','href="index.html#');
const end=home.slice(home.indexOf('<footer')).replace('href="#top"','href="index.html"');
const headingId=s=>s.replace(/<[^>]+>/g,'').replace(/&[^;]+;/g,'').toLowerCase().replace(/[^\w\- ]/g,'').replaceAll(' ','-');
for(const [page,title,file,description] of docs){
 const nav=sections.map(([heading,entries])=>`<div class="label">${heading}</div>`+
  entries.map(([key,name])=>`<a href="${key}.html"${page===key?' class="current" aria-current="page"':''}>${name}</a>`).join('')).join('');
 const source=readFileSync('../'+file,'utf8');
 const body=marked.parse(source.replace(/^# \d+\. /,'# ')
 .replace(/^# Conformance$/m, page==='interop'?'# '+title:'$&')
 // In the repository a page is known by its number; here by its name.
 .replace(/\[\d\d\]\(([^)#]*)/g,(_,path)=>{
  const loc=relative(resolve('..'),resolve('..',dirname(file),path));
  return '['+(docs.find(d=>d[2]===loc)?.[1]??readFileSync('../'+loc,'utf8').match(/^# (?:\d+\. )?(.*)/)[1])+']('+path;
 }))
 // Keep the original Markdown anchor even when the visible title omits its number.
 .replace('<h1>',()=>'<h1 id="'+headingId(source.match(/^# (.+)/m)[1])+'">')
 .replace(/<h([23])>(.*?)<\/h\1>/g,(_,n,s)=>'<h'+n+' id="'+headingId(s)+'">'+s+'</h'+n+'>')
 .replace(/href="(?!https?:|#)([^"]+)"/g,(_,url)=>{
 const [path,hash]=url.split('#');
 const loc=relative(resolve('..'),resolve('..',dirname(file),path));
 const ref=docs.find(d=>d[2]===loc);
 const target=ref?ref[0]+'.html':loc==='schemas/message.schema.json'||loc==='schemas'?'message.schema.json':'https://github.com/alikarim/elasticmessage/blob/main/'+loc;
 return 'href="'+target+(hash?'#'+hash:'')+'"';
 });
 writeFileSync('public/'+page+'.html',start.replace(homeMetadata,metadata(page,title+' — Elastic Message',description))+`<main class="wrap manual" id="top"><aside class="chapters">${nav}<a href="message.schema.json">JSON Schema ↗</a><a href="vectors.zip" download>Test vectors ↓</a></aside><article class="reader">${body}</article></main>`+end);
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
// Browsers and link previews keep pictures, styles and scripts for hours, but ask for each page again. So a page names
// these files with a part of their hash: a changed file has a new address, and nobody sees the old one on a new page.
const known={};
const fresh=file=>known[file]??=file+'?v='+createHash('sha256').update(readFileSync('public/'+file)).digest('hex').slice(0,8);
for(const page of readdirSync('public').filter(f=>f.endsWith('.html'))){
 const before=readFileSync('public/'+page,'utf8');
 const after=before.replace(/((?:src|href|content|poster)=")((?:https:\/\/elasticmessage\.com)?\/)?([\w-]+\.(?:svg|png|css|js|mp4))(?:\?v=\w+)?"/g,(_,start,at='',file)=>start+at+fresh(file)+'"');
 if(after!==before) writeFileSync('public/'+page,after);
}

// Check fragment links only after all destination pages have been generated.
const htmlPages=new Map(readdirSync('public').filter(f=>f.endsWith('.html')).map(f=>[f,readFileSync('public/'+f,'utf8')]));
for(const [file,html] of htmlPages){
 for(const [,target,id] of html.matchAll(/href="([\w-]+\.html)?#([^"]+)"/g)){
  if(!htmlPages.get(target||file)?.includes('id="'+decodeURIComponent(id)+'"'))
   throw Error(file+' links to a missing section in '+(target||file)+'#'+id);
 }
}
