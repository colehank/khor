// Existing Lab only: account writes are intercepted, never sent to a provider.
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import {chromium} from 'playwright-core';
assert(process.env.CHECK_OUT);await fs.mkdir(process.env.CHECK_OUT,{recursive:true});
const browser=await chromium.launch({channel:'chrome',headless:true}),results=[];
try{for(const width of (process.env.QUOTA_WIDTHS??'1200,390').split(',').map(Number)){
 const page=await browser.newPage({viewport:{width,height:850},isMobile:width<600,hasTouch:width<600,colorScheme:'dark'}),errors=[];page.setDefaultTimeout(10000);page.on('pageerror',error=>errors.push(error.message));
 try{
  await page.goto('http://127.0.0.1:25000/?scene=quota&data=fixture');await page.locator('[data-pane-new]:visible').first().click();const form=page.locator('[data-quota-register-page]'),header=page.locator('[data-quota-register-header]');await form.waitFor();
  assert.equal(await page.getByRole('dialog').count(),0,'quota creation lives inside the existing pane');await form.locator('[data-pi-account-form]').waitFor();
  const labelStyle=async node=>node.evaluate(element=>{const style=getComputedStyle(element);return {size:style.fontSize,line:style.lineHeight,weight:style.fontWeight,color:style.color};});
  const expectedLabel=await labelStyle(form.getByText('类型',{exact:true}));
  for(const label of await form.locator('[data-pi-account-form] label').all())assert.deepEqual(await labelStyle(label),expectedLabel,'type, machine, provider and name share one field-label style');
  const avatar=await form.locator('[data-pi-account-form] .lg-input-icon').first().evaluate(slot=>{const face=slot.firstElementChild.getBoundingClientRect(),field=slot.parentElement.getBoundingClientRect();return {face:face.y+face.height/2,field:field.y+field.height/2};});
  assert(Math.abs(avatar.face-avatar.field)<.5,'the rich Combobox machine face is vertically centered in the actual field');
  const pick=async kind=>{await form.locator('[data-popup-button]').first().getByRole('button').click();await page.locator(`[data-quota-kind-pick="${kind}"]`).click();};
  assert(await form.evaluate(node=>node.scrollWidth<=node.clientWidth+1));await page.screenshot({path:process.env.CHECK_OUT+`/model-${width}.png`});
  await pick('bill');const create=form.locator('[data-quota-create]');await create.waitFor();await create.click();await form.locator('[data-dialog-why]').waitFor();assert.equal(await page.locator('#khor-quota-name').evaluate(node=>document.activeElement===node),true);
  await form.locator('[data-quota-name]').fill('Isolated quota account');await form.locator('[data-quota-address]').fill('https://quota-fixture.invalid');await form.locator('[data-quota-key]').fill('fixture-only-secret');
  await page.evaluate(()=>{const original=window.fetch;window.__quotaWrite={calls:[],reply:null};window.fetch=async(input,init)=>{const request=new Request(input,init);if(!new URL(request.url).pathname.endsWith('/register_account'))return original(input,init);window.__quotaWrite.calls.push(await request.clone().json());return new Promise(resolve=>{window.__quotaWrite.reply=()=>resolve(new Response(JSON.stringify('Isolated account write refused'),{status:400,headers:{'Content-Type':'application/json'}}));});};});
  await create.click();await page.waitForFunction(()=>window.__quotaWrite.calls.length===1);assert(await header.getByRole('button',{name:'返回',exact:true}).isDisabled(),'noncancellable writes keep the header back action disabled');
  const payload=await page.evaluate(()=>{const {key,...body}=window.__quotaWrite.calls[0];return {...body,keyPresent:key==='fixture-only-secret'};});assert.equal(payload.kind,'bill');assert.equal(payload.provider,'newapi');assert(payload.keyPresent);assert.equal(payload.name,'Isolated quota account');
  await page.evaluate(()=>window.__quotaWrite.reply());await form.locator('[data-quota-dialog-error]').waitFor();assert(await create.isEnabled());
  assert(await form.evaluate(node=>node.scrollWidth<=node.clientWidth+1),'stacked fields fit a sidebar on either screen size');assert.equal(await form.locator('.lg-scroll-view').count(),0,'ListPane owns the only form viewport');await page.screenshot({path:process.env.CHECK_OUT+`/bill-${width}.png`});
  await pick('sub');await form.locator('[data-subscription-body]').waitFor();assert.equal(await page.getByRole('dialog').count(),0);assert(await form.evaluate(node=>node.scrollWidth<=node.clientWidth+1));
  await header.getByRole('button',{name:'返回',exact:true}).click();await form.waitFor({state:'detached'});await page.locator('[data-quota-list]:visible').waitFor();assert.deepEqual(errors,[]);results.push({width,ok:true});
 }catch(error){await page.screenshot({path:process.env.CHECK_OUT+`/failed-${width}.png`});results.push({width,ok:false,error:error.message,errors});}await page.close();
}}finally{await browser.close();}
await fs.writeFile(process.env.CHECK_OUT+'/results.json',JSON.stringify(results,null,2));console.log(JSON.stringify(results));if(results.some(result=>!result.ok))process.exitCode=1;
