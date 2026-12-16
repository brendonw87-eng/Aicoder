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
 const ctx={valid:true,buildRun:null,controller:null,switching:false,historyLoading:false,activeProject:'old',activeSession:'old-session',conversationGeneration:'old-generation',el:id=>elements[id],confirm:()=>allow,post:()=>post(elements),restoreHistory:async()=>{ctx.conversationGeneration='new-generation';return true;},projects:async()=>{},showWorkspaceView:name=>{ctx.view=name;}};
 const run=vm.runInNewContext(source.slice(start,end)+'\nswitchSession',ctx);
 return {run,elements,ctx};
}
test('declined switch preserves unsent draft',async()=>{
 const h=switchHarness(false,()=>assert.fail('unexpected request'));
 await h.run('new');assert.equal(h.elements.prompt.value,'private draft');
});
test('confirmed switch clears and locks draft during replacement',async()=>{
 const h=switchHarness(true,async e=>{assert.equal(e.prompt.value,'');assert.equal(e.prompt.disabled,true);e.prompt.value='injected draft';return {ok:true,json:async()=>({session:'new-session'})};});
 await h.run('new');assert.equal(h.elements.prompt.value,'');assert.equal(h.elements.prompt.disabled,false);assert.equal(h.elements.send.disabled,false);assert.equal(h.ctx.view,"Chat");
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

function councilHarness(handler,allow=true){
 const rows=[],requests=[];
 const elements={reviewCouncilPlan:{},proposalJson:{value:'',focus(){}},reviewProposal:{onclick(){}},loadCouncilHistory:{},restoreCouncil:{},councilHistory:{value:'saved',replaceChildren(){},append(){}},followCouncil:{checked:false},synthesisCouncil:{value:''},synthesisOptions:{options:[],replaceChildren(){this.options=[];},append(o){this.options.push(o.value);}},startCouncil:{},cancelCouncil:{},discoverCouncil:{},eligibleCouncil:{replaceChildren(){},append(){}},useCouncilModels:{},councilModels:{value:'one/model\ntwo/model'},councilPrompt:{value:'Plan next step'},councilStatus:{},councilMessages:{replaceChildren(){rows.length=0;},append(a){rows.push(a.textContent);}},send:{}};
 const ctx={parsePlanProposal:raw=>{const p=JSON.parse(raw);if(!p.title||!Array.isArray(p.milestones))throw Error('Invalid proposal');return p;},valid:true,memoryProject:'project-a',buildRun:null,controller:null,switching:false,historyLoading:false,planBusy:false,executionBusy:false,conversationGeneration:'generation',TextEncoder,crypto:require('node:crypto').webcrypto,el:id=>elements[id],document:{createElement:()=>({textContent:''})},confirm:()=>allow,buildControls(){},planRequest:async(action,id,fields={})=>handler({action,id,...fields}),post:async(route,body)=>{const req=JSON.parse(body);requests.push(req);return {ok:true,json:async()=>handler(req)};}};
 const start=source.indexOf('let councilProposal=null;'),end=source.indexOf('function planInput(value)',start);
 assert.ok(start>=0&&end>start);
 vm.runInNewContext(source.slice(start,end),ctx);
 return {ctx,elements,rows,requests,start:()=>elements.startCouncil.onclick(),cancel:()=>elements.cancelCouncil.onclick()};
}
test('Council attributes model findings as literal text and releases busy gate',async()=>{
 const h=councilHarness(req=>({execution_id:req.execution_id,status:'completed',model_requests:2,findings:[{model:'one/model',status:'completed',text:'<script>unsafe</script>'},{model:'two/model',status:'completed',text:'Review'}]}));
 await h.start();
 assert.equal(h.requests.length,1);assert.equal(h.requests[0].confirm,true);
 assert.match(h.requests[0].execution_id,/^[a-f0-9]{32}$/);
 assert.deepEqual(h.rows,['You: Plan next step','one/model: <script>unsafe</script>','two/model: Review']);
 assert.equal(h.ctx.buildRun,null);assert.equal(h.elements.send.disabled,false);
 assert.match(h.elements.councilStatus.textContent,/completed/);
});
test('Council rejects duplicate models and declined confirmation without dispatch',async()=>{
 const h=councilHarness(()=>assert.fail('unexpected dispatch'));
 h.elements.councilModels.value='one/model\none/model';await h.start();assert.equal(h.requests.length,0);
 const denied=councilHarness(()=>assert.fail('unexpected dispatch'),false);await denied.start();assert.equal(denied.requests.length,0);
});
test('Council rejects mismatched attribution without displaying partial findings',async()=>{
 const h=councilHarness(req=>({execution_id:req.execution_id,status:'completed',model_requests:2,findings:[{model:'one/model',status:'completed',text:'First'},{model:'unknown/model',status:'completed',text:'Wrong'}]}));
 await h.start();assert.deepEqual(h.rows,['You: Plan next step']);assert.match(h.elements.councilStatus.textContent,/rejected/);
});
test('Council cancellation targets active identity and blocks overlapping consultation',async()=>{
 let settle;const h=councilHarness(req=>req.action==='council_cancel'?{accepted:true}:new Promise(resolve=>{settle=()=>resolve({execution_id:req.execution_id,status:'cancelled',model_requests:1,findings:[]});}));
 const running=h.start();await Promise.resolve();await Promise.resolve();
 assert.equal(h.elements.send.disabled,true);assert.equal(h.elements.cancelCouncil.disabled,false);
 await h.start();assert.equal(h.requests.length,1);
 await h.cancel();assert.equal(h.requests[1].execution_id,h.requests[0].execution_id);assert.equal(h.requests[1].action,'council_cancel');
 assert.match(h.elements.councilStatus.textContent,/Cancellation requested/);
 settle();await running;assert.equal(h.ctx.buildRun,null);assert.match(h.elements.councilStatus.textContent,/cancelled/);
});

test('Council discovery uses metadata request and does not dispatch inference',async()=>{
 const h=councilHarness(req=>{assert.equal(req.action,'council_models');return {models:['one/model','two/model']};});
 await h.elements.discoverCouncil.onclick();assert.equal(h.requests.length,1);assert.match(h.elements.councilStatus.textContent,/Select two to four configured models/);
 h.elements.eligibleCouncil.selectedOptions=[{value:'one/model'},{value:'two/model'}];h.elements.useCouncilModels.onclick();assert.equal(h.elements.councilModels.value,'one/model\ntwo/model');assert.deepEqual(h.elements.synthesisOptions.options,['one/model','two/model']);
});

test('Council restores only matching project and consultation',async()=>{
 const h=councilHarness(req=>({id:req.id,record:{execution_id:req.execution_id,prompt:'Prior question',result:{findings:[{model:'one/model',status:'completed',text:'Prior answer'}]}}}));
 await h.elements.restoreCouncil.onclick();
 assert.deepEqual(h.rows,['You: Prior question','one/model: Prior answer']);
 assert.match(h.elements.councilStatus.textContent,/restored/);
 const other=councilHarness(req=>({id:'another-project',record:{execution_id:req.execution_id,prompt:'Private',result:{findings:[]}}}));
 await other.elements.restoreCouncil.onclick();assert.deepEqual(other.rows,[]);
});
test('Council ignores history response after project changes',async()=>{
 let finish;const h=councilHarness(()=>new Promise(resolve=>{finish=resolve;}));
 const pending=h.elements.restoreCouncil.onclick();
 h.ctx.memoryProject='project-b';
 finish({id:'project-a',record:{execution_id:'saved',prompt:'Private',result:{findings:[]}}});
 await pending;assert.deepEqual(h.rows,[]);
});

test('Council follow-up sends explicit parent identity, not client-supplied history',async()=>{
 const h=councilHarness(req=>({execution_id:req.execution_id,status:'cancelled',model_requests:0,findings:[]}));
 h.elements.followCouncil.checked=true;await h.start();assert.equal(h.requests[0].parent_execution_id,'saved');assert.equal(h.requests[0].id,'project-a');assert.equal(h.requests[0].prompt,'Plan next step');assert.equal(h.requests[0].history,undefined);
});

test('Council explicitly authorizes selected synthesis model and renders proposal',async()=>{
 const h=councilHarness(req=>({execution_id:req.execution_id,status:'completed',model_requests:3,findings:[{model:'one/model',status:'completed',text:'First'},{model:'two/model',status:'completed',text:'Second'}],consolidated:{model:'one/model',text:'Combined plan'}}));
 h.elements.synthesisCouncil.value='one/model';await h.start();assert.equal(h.requests[0].synthesis_model,'one/model');assert.match(h.rows.at(-1),/Combined plan/);
});

test('Council plan review stages proposal only and refuses cross-project reuse',async()=>{
 const raw=JSON.stringify({title:'Plan',description:'Scope',milestones:[]});
 const h=councilHarness(req=>({execution_id:req.execution_id,status:'completed',model_requests:3,findings:[{model:'one/model',status:'completed',text:'First'},{model:'two/model',status:'completed',text:'Second'}],consolidated:{model:'one/model',text:raw}}));
 h.elements.synthesisCouncil.value='one/model';await h.start();assert.equal(h.elements.reviewCouncilPlan.disabled,false);let reviewed=0;h.elements.reviewProposal.onclick=()=>reviewed++;h.elements.reviewCouncilPlan.onclick();assert.equal(h.elements.proposalJson.value,raw);assert.equal(reviewed,1);assert.equal(h.requests.length,1);
 h.ctx.memoryProject='project-b';h.elements.proposalJson.value='';h.elements.reviewCouncilPlan.onclick();assert.equal(h.elements.proposalJson.value,'');assert.equal(reviewed,1);
});


test('workspace navigation preserves controls and switches exactly one accessible view',()=>{
 const start=source.indexOf('function showWorkspaceView(name)'),end=source.indexOf('function message(role,text)',start);
 assert.ok(start>=0&&end>start);
 const elements={projectToggle:{setAttribute(key,value){this[key]=value;}},projectSidebar:{dataset:{}}};for(const name of ['Chat','Council','Memory','Plan']){elements['view'+name]={setAttribute(key,value){this[key]=value;}};elements[name.toLowerCase()+'View']={hidden:name!=='Chat'};}
 const show=vm.runInNewContext(source.slice(start,end)+'\nshowWorkspaceView',{el:id=>elements[id]});
 for(const name of ['Chat','Council','Memory','Plan']){elements['view'+name].onclick();for(const other of ['Chat','Council','Memory','Plan']){assert.equal(elements[other.toLowerCase()+'View'].hidden,other!==name);assert.equal(elements['view'+other]['aria-pressed'],String(other===name));}}
 assert.equal(show('unknown'),false);assert.equal(elements.planView.hidden,false);
 elements.projectToggle.onclick();assert.equal(elements.projectSidebar.dataset.mobileCollapsed,'true');assert.equal(elements.projectToggle['aria-expanded'],'false');assert.equal(elements.planView.hidden,false);
 elements.projectToggle.onclick();assert.equal(elements.projectSidebar.dataset.mobileCollapsed,'false');assert.equal(elements.projectToggle['aria-expanded'],'true');assert.equal(elements.planView.hidden,false);
});
test('responsive workspace retains unique original controls and initial Chat view',()=>{
 const page=source.slice(source.indexOf('const LIVE_CHAT_PAGE:'),source.indexOf('</script>',source.indexOf('const LIVE_CHAT_PAGE:')));
 for(const id of ['projectToggle','projectSidebar','projects','conversationList','messages','form','send','stop','startCouncil','cancelCouncil','memoryList','saveMemory','approvePlan','startBuild','reviewCouncilPlan'])assert.equal(page.split('id="'+id+'"').length,2,id);
 assert.match(page,/grid-template-columns:minmax\(230px,280px\)/);assert.match(page,/@media\(max-width:700px\)/);
 assert.match(page,/id="chatView" class="workspace-panel" aria-label="Conversation">/);
 for(const view of ['council','memory','plan'])assert.match(page,new RegExp('id="'+view+'View"[^>]* hidden>'));
});

 test('memory search filters names and content without changing stored data',()=>{
 const start=source.indexOf('function filterMemoryRows()'),end=source.indexOf('async function loadMemories',start);
 const rows=[{dataset:{search:'goal local storage'}},{dataset:{search:'decision subscription only'}}];
 const elements={memorySearch:{value:'STORAGE'},memoryList:{children:rows}};
 vm.runInNewContext(source.slice(start,end),{el:id=>elements[id]});elements.memorySearch.oninput();assert.equal(rows[0].hidden,false);assert.equal(rows[1].hidden,true);elements.memorySearch.value='';elements.memorySearch.oninput();assert.equal(rows[1].hidden,false);
 });
