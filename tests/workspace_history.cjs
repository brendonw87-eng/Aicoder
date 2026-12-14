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
