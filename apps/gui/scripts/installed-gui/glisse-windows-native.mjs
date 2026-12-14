// Windows installed-only connection proof. No standalone browser fallback.
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {realpath} from 'node:fs/promises';
import {basename,isAbsolute,join,relative} from 'node:path';
import {createHash} from 'node:crypto';
const valueOrNull=value=>Number.isFinite(value)&&value>1?value:null;
const digest=value=>createHash('sha256').update(value).digest('hex');
const processScript=String.raw`
$ErrorActionPreference='Stop'
[Console]::InputEncoding=[Text.UTF8Encoding]::new($false)
$taskRequest=[Console]::In.ReadToEnd()|ConvertFrom-Json
function FullPath([string]$value){if($value.StartsWith('\\?\')){$value=$value.Substring(4)};return [IO.Path]::GetFullPath($value).TrimEnd('\')}
$taskApp=Get-CimInstance Win32_Process -Filter ('ProcessId='+[uint32]$taskRequest.appPid)
$taskConnection=Get-NetTCPConnection -State Listen -LocalPort ([int]$taskRequest.port)|Sort-Object OwningProcess|Select-Object -First 1
$taskBrowser=Get-CimInstance Win32_Process -Filter ('ProcessId='+[uint32]$taskConnection.OwningProcess)
$taskDescendant=$false;$taskWalk=$taskBrowser;$taskVisited=@{}
for($taskStep=0;$taskStep -lt 64 -and $null -ne $taskWalk;$taskStep++){
 if([uint32]$taskWalk.ProcessId -eq [uint32]$taskRequest.appPid){$taskDescendant=$true;break}
 $taskParent=[uint32]$taskWalk.ParentProcessId
 if($taskParent -eq 0 -or $taskVisited.ContainsKey($taskParent)){break}
 $taskVisited[$taskParent]=$true
 $taskWalk=Get-CimInstance Win32_Process -Filter ('ProcessId='+$taskParent)
}
$taskProfileMatch=$false
$taskMatch=[regex]::Match([string]$taskBrowser.CommandLine,'--user-data-dir(?:=|\s+)(?:"([^"]+)"|(\S+))',[Text.RegularExpressions.RegexOptions]::IgnoreCase)
if($taskMatch.Success){
 $taskActual=if($taskMatch.Groups[1].Success){$taskMatch.Groups[1].Value}else{$taskMatch.Groups[2].Value}
 $taskActual=FullPath $taskActual;$taskExpected=FullPath ([string]$taskRequest.profile)
 $taskProfileMatch=$taskActual.Equals($taskExpected,[StringComparison]::OrdinalIgnoreCase) -or $taskActual.StartsWith($taskExpected+'\',[StringComparison]::OrdinalIgnoreCase)
}
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Rc44DisplayCaps {
 [DllImport("user32.dll")] public static extern IntPtr GetDC(IntPtr window);
 [DllImport("user32.dll")] public static extern int ReleaseDC(IntPtr window,IntPtr dc);
 [DllImport("gdi32.dll")] public static extern int GetDeviceCaps(IntPtr dc,int index);
}
'@
$taskWindow=[Diagnostics.Process]::GetProcessById([int]$taskRequest.appPid).MainWindowHandle
$taskDC=[Rc44DisplayCaps]::GetDC($taskWindow)
$taskRefresh=$null
if($taskDC -ne [IntPtr]::Zero){try{$taskRate=[Rc44DisplayCaps]::GetDeviceCaps($taskDC,116);if($taskRate -gt 1 -and $taskRate -le 1000){$taskRefresh=$taskRate}}finally{[void][Rc44DisplayCaps]::ReleaseDC($taskWindow,$taskDC)}}
[pscustomobject]@{
 windowFound=($taskWindow -ne [IntPtr]::Zero)
 refreshHz=$taskRefresh
 appAlive=($null -ne $taskApp)
 imageMatches=((FullPath ([string]$taskApp.ExecutablePath)).Equals((FullPath ([string]$taskRequest.application)),[StringComparison]::OrdinalIgnoreCase))
 browserName=[string]$taskBrowser.Name
 descendsFromApp=$taskDescendant
 profileMatches=$taskProfileMatch
 appPid=[uint32]$taskApp.ProcessId
 browserPid=[uint32]$taskBrowser.ProcessId
 appStart=$taskApp.CreationDate.ToUniversalTime().Ticks.ToString()
 browserStart=$taskBrowser.CreationDate.ToUniversalTime().Ticks.ToString()
}|ConvertTo-Json -Compress
`;
export function validateNativeProcessFacts(value,appPid){
 for(const key of ['appAlive','imageMatches','descendsFromApp','profileMatches','windowFound'])assert.equal(value[key],true,'native ownership check failed: '+key);
 assert.equal(value.appPid,appPid);assert.equal(String(value.browserName).toLowerCase(),'msedgewebview2.exe');assert(value.browserPid>0&&value.appStart&&value.browserStart);
 return value;
}
async function processFacts(request){
 const executable=join(process.env.SystemRoot,'System32','WindowsPowerShell','v1.0','powershell.exe');
 const system=Object.fromEntries(Object.entries(process.env).filter(([key])=>/^(SystemRoot|WinDir|ComSpec|TEMP|TMP|Path|PATHEXT)$/i.test(key)));
 const child=spawn(executable,['-NoProfile','-NonInteractive','-EncodedCommand',Buffer.from(processScript,'utf16le').toString('base64')],{env:system,stdio:['pipe','pipe','pipe'],windowsHide:true});
 let stdout='',stderr='';child.stdout.setEncoding('utf8').on('data',chunk=>{stdout=(stdout+chunk).slice(-16384)});child.stderr.setEncoding('utf8').on('data',chunk=>{stderr=(stderr+chunk).slice(-1024)});
 const result=new Promise((resolve,reject)=>{child.once('error',()=>reject(Error('native process proof could not start')));child.once('exit',code=>code===0?resolve():reject(Error('native process proof failed')))});
 const timer=setTimeout(()=>child.kill(),20_000);child.stdin.end(JSON.stringify(request));
 try{await result;return validateNativeProcessFacts(JSON.parse(stdout.replace(/^\uFEFF/,'').trim()),request.appPid);}finally{clearTimeout(timer);void stderr;}
}
export function validBundledUrl(url){try{const parsed=new URL(url);return ['http:','https:'].includes(parsed.protocol)&&parsed.hostname==='tauri.localhost';}catch{return false;}}
export async function windowsNativeTargetVerifier(page,{endpoint,appPid,application,webviewProfile}){
 assert(process.platform==='win32'&&process.env.GITHUB_ACTIONS==='true'&&process.env.RUNNER_ENVIRONMENT==='github-hosted','run only in the owned Windows installed-app job');
 assert(Number.isInteger(appPid)&&appPid>0);assert(isAbsolute(application)&&isAbsolute(webviewProfile));assert(basename(webviewProfile).startsWith('private-webview-'));
 const temp=await realpath(process.env.RUNNER_TEMP),profile=await realpath(webviewProfile),binary=await realpath(application);
 for(const path of [profile,binary]){const nested=relative(temp,path);assert(nested&&!nested.startsWith('..')&&!isAbsolute(nested),'native process/profile must belong to this CI isolation root');}
 const address=new URL(endpoint);assert(address.protocol==='http:'&&address.hostname==='127.0.0.1'&&Number(address.port)>0&&!address.username&&!address.password&&!address.search&&!address.hash);
 const originalUrl=page.url();assert(validBundledUrl(originalUrl),'start from the actual packaged application');const original=new URL(originalUrl),allowed=new Set();
 const session=await page.context().newCDPSession(page);await session.send('Page.enable');
 const initial=(await session.send('Target.getTargetInfo')).targetInfo;assert.equal(initial.type,'page');
 const browserVersion=await session.send('Browser.getVersion');assert(browserVersion.protocolVersion&&browserVersion.product);
 let baseline;
 const verify=async candidate=>{
  assert(candidate===page&&!page.isClosed(),'the native WebView page object changed');
  const info=(await session.send('Target.getTargetInfo')).targetInfo;assert.equal(info.targetId,initial.targetId);assert.equal(info.type,'page');
  const current=new URL(page.url()),isApplication=current.origin===original.origin&&current.pathname===original.pathname;
  assert(isApplication||allowed.has(current.origin+current.pathname),'unexpected top-level navigation escaped the installed comparison');
  const targets=await fetch(address.origin+'/json/list',{signal:AbortSignal.timeout(5000)}).then(response=>{assert(response.ok);return response.json();});assert(targets.some(target=>target.id===info.targetId&&target.type==='page'),'CDP page no longer belongs to the owned endpoint');
  const facts=await processFacts({appPid,port:Number(address.port),profile,application:binary});
  const proof={runtime:'WebView2',refreshHz:valueOrNull(facts.refreshHz),targetProof:digest(JSON.stringify({appPid:facts.appPid,browserPid:facts.browserPid,appStart:facts.appStart,browserStart:facts.browserStart,target:info.targetId,profile:digest(profile),binary:digest(binary)}))};
  if(baseline)assert.deepEqual(proof,baseline,'the installed native process or target was replaced');else baseline=proof;
  return proof;
 };
 await verify(page);
 return{verify,session,originalUrl,allowFixture(origin){const parsed=new URL(origin);assert(parsed.protocol==='http:'&&parsed.hostname==='127.0.0.1');for(const file of ['sdk.html','styled-empty.html'])allowed.add(parsed.origin+'/'+file);},async close(){await session.detach();}};
}
