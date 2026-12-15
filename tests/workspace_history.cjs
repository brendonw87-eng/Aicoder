// Run from repository root: node --test tests/workspace_history.cjs
const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const source=fs.readFileSync('src/workspace_mode.rs','utf8');
const start=source.indexOf('let historyLoading=false;');
const end=source.indexOf('\nlet memoryProject=',start);
assert.ok(start>=0&&end>start,'production history restoration not found');
function harness(post,switching=false){
 const elements={send:{disabled:true},status:{textContent:''}};
 const messages=[];
 const restore=vm.runInNewContext(source.slice(start,end)+'\nrestoreHistory',{
  valid:true,switching,post,el:id=>elements[id],message:(role,text)=>messages.push([role,text])
 });
 return {restore,elements,messages};
}
const success=()=>({ok:true,json:async()=>({generation:'test-generation',messages:[{role:'user',text:'Hello'}]})});
test('overlapping history requests rejected',async()=>{
 let release;const pending=new Promise(resolve=>{release=resolve;});
 const h=harness(()=>pending);const first=h.restore();
 assert.equal(await h.restore(),false);assert.equal(h.elements.send.disabled,true);
 release(success());assert.equal(await first,true);assert.equal(h.elements.send.disabled,false);
 assert.deepEqual(h.messages,[['You','Hello']]);
});
test('failed history recovery keeps submission disabled',async()=>{
 const h=harness(async()=>({ok:false,json:async()=>({error:'No active session'})}));
 assert.equal(await h.restore(),false);assert.equal(h.elements.send.disabled,true);
 assert.equal(h.elements.status.textContent,'History unavailable.');
});
test('session switching keeps submission disabled',async()=>{
 const h=harness(async()=>success(),true);
 assert.equal(await h.restore(),true);assert.equal(h.elements.send.disabled,true);
});

test('missing session generation keeps submission disabled',async()=>{
 const h=harness(async()=>({ok:true,json:async()=>({messages:[]})}));
 assert.equal(await h.restore(),false);assert.equal(h.elements.send.disabled,true);
});

test('empty session generation keeps submission disabled',async()=>{
 const h=harness(async()=>({ok:true,json:async()=>({generation:' ',messages:[]})}));
 assert.equal(await h.restore(),false);assert.equal(h.elements.send.disabled,true);
});

test('session conflict disables sending until conversation recovery',async()=>{
 const marker='el("form").addEventListener("submit",';
 const begin=source.indexOf(marker),end=source.indexOf('\n</script>',begin);
 assert.ok(begin>=0&&end>begin);
 const elements={form:{addEventListener:(_,fn)=>{submit=fn;}},send:{disabled:false},stop:{disabled:true},prompt:{value:'hello'},status:{textContent:''}};
 let submit,calls=0;
 const ctx={valid:true,buildRun:null,switching:false,conversationGeneration:'old',controller:null,turn:null,AbortController,crypto:require('node:crypto').webcrypto,el:id=>elements[id],message:()=>({textContent:''}),post:async()=>{calls++;return {status:409,ok:false};},readEvents:async()=>assert.fail('conflict must not stream')};
 vm.runInNewContext(source.slice(begin,end),ctx);
 await submit({preventDefault(){}});
 assert.equal(ctx.conversationGeneration,null);
 assert.equal(elements.send.disabled,true);
 assert.match(elements.status.textContent,/reopen/i);
 elements.prompt.value='retry';
 await submit({preventDefault(){}});
 assert.equal(calls,1);
});

test('malformed history never partially renders or enables submission',async()=>{
 const h=harness(async()=>({ok:true,json:async()=>({generation:'test-generation',messages:[{role:'user',text:'Hello'},null]})}));
 assert.equal(await h.restore(),false);
 assert.equal(h.elements.send.disabled,true);
 assert.deepEqual(h.messages,[]);
});

function switchHarness(allow,post){
 const elements={prompt:{value:'private draft',disabled:false},send:{disabled:false},switchStatus:{textContent:''},messages:{replaceChildren(){}}};
 const start=source.indexOf('async function switchSession('),end=source.indexOf('\nel("newConversation")',start);
 assert.ok(start>=0&&end>start);
 const ctx={valid:true,buildRun:null,controller:null,switching:false,historyLoading:false,activeProject:'old',activeSession:'old-session',conversationGeneration:'old-generation',el:id=>elements[id],confirm:()=>allow,post:()=>post(elements),restoreHistory:async()=>{ctx.conversationGeneration='new-generation';return true;},projects:async()=>{}};
 const run=vm.runInNewContext(source.slice(start,end)+'\nswitchSession',ctx);
 return {run,elements,ctx};
}
test('declined switch preserves unsent draft',async()=>{
 const h=switchHarness(false,()=>assert.fail('unexpected request'));
 await h.run('new');assert.equal(h.elements.prompt.value,'private draft');
});
test('confirmed switch clears and locks draft during replacement',async()=>{
 const h=switchHarness(true,async e=>{assert.equal(e.prompt.value,'');assert.equal(e.prompt.disabled,true);e.prompt.value='injected draft';return {ok:true,json:async()=>({session:'new-session'})};});
 await h.run('new');assert.equal(h.elements.prompt.value,'');assert.equal(h.elements.prompt.disabled,false);assert.equal(h.elements.send.disabled,false);
});
test('failed switch clears identity and disables sending',async()=>{
 const h=switchHarness(true,async()=>({ok:false,json:async()=>({})}));
 await h.run('new');assert.equal(h.ctx.activeSession,null);assert.equal(h.ctx.conversationGeneration,null);assert.equal(h.elements.send.disabled,true);assert.equal(h.elements.prompt.disabled,false);
});

test('active Build blocks conversation switching',async()=>{
 const h=switchHarness(true,()=>assert.fail('Build must block switch'));
 h.ctx.buildRun={id:'active-build'};
 await h.run('new');assert.equal(h.elements.prompt.value,'private draft');
});
