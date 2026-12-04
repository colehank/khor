import {useState} from 'react';
import {createRoot} from 'react-dom/client';
import 'glisse/styles.css';
import '@/styles/tokens.css';
import '@/styles/app.css';
import '@/styles/glisse-theme.css';
import {Dialog,DialogContent,DialogTitle,DialogFooter,DialogTrigger,DialogClose,TaskOverlay,TaskActions} from '@/components/ui/dialog';
import {AppMenu,DropdownMenu,DropdownMenuTrigger,DropdownMenuContent,DropdownMenuCheckboxItem} from '@/components/ui/dropdown-menu';
import {Popover,PopoverContent,PopoverTrigger} from '@/components/ui/popover';
import {Button} from '@/components/ui/button';
import {useShortcuts} from '@/lib/shortcuts';
import {PopupButton,MultiPopupButton} from '@/components/ui/popup-button';

// Mirrors a kept domain owner's visibility gate. This does not mount the
// terminal transport or simulate its OSC52 parser.
function KeptQuestionProbe(){
 const [active,setActive]=useState(false),[pending,setPending]=useState(false),[accepted,setAccepted]=useState(0),[front,setFront]=useState(0);
 return <>
  <button data-kept-request onClick={()=>setPending(true)}>Background request</button>
  <button data-kept-toggle onClick={()=>setActive(value=>!value)}>Toggle owner</button>
  <button data-kept-front onClick={()=>setFront(value=>value+1)}>Foreground action</button>
  <output data-kept-state>{JSON.stringify({active,pending,accepted,front})}</output>
  <div aria-hidden={!active||undefined} style={active?{display:'contents'}:{visibility:'hidden',pointerEvents:'none',position:'absolute',inset:0,display:'flex'}}>
   <Dialog open={active&&pending} onOpenChange={open=>{if(!open)setPending(false);}}>
    <DialogContent data-kept-question><DialogTitle>Background owner question</DialogTitle><DialogFooter>
     <Button data-kept-accept onClick={()=>{setAccepted(value=>value+1);setPending(false);}}>Accept background request</Button>
    </DialogFooter></DialogContent>
   </Dialog>
  </div>
 </>;
}

function Fixture(){
 const [task,setTask]=useState(false),[selection,setSelection]=useState(false),[saved,setSaved]=useState(''),[dirty,setDirty]=useState(false),[value,setValue]=useState('first'),[checked,setChecked]=useState(false),[multi,setMulti]=useState<string[]>([]),[popupAction,setPopupAction]=useState(0);
 const [searchOpen,setSearchOpen]=useState(false);
 useShortcuts({locked:false,go:()=>{},settings:()=>{},me:()=>{},doctor:()=>{},closePage:null,lock:null,find:()=>setSearchOpen(true),import:()=>{},toggleList:null,listFolded:false,order:[]});
 return <main style={{padding:30}}>
  <KeptQuestionProbe/>
  {searchOpen&&<input data-shortcut-search autoFocus aria-label="Shell search" onKeyDown={event=>{if(event.key==='Escape'){event.preventDefault();setSearchOpen(false);}}}/>}
  <button data-open-task onClick={()=>{setDirty(false);setTask(true);}}>Edit</button>
  <button data-open-selection onClick={()=>setSelection(true)}>Choose</button>
  <output data-saved>{saved}</output>
  <AppMenu aria-label="Actions" data-plain-menu items={[{label:'Open editor',onSelect:()=>setTask(true)},'separator',{label:'Unavailable',disabled:true}]}/>
  <Dialog><DialogTrigger asChild><button data-confirm-trigger>Confirm</button></DialogTrigger><DialogContent data-confirm><DialogTitle>Continue?</DialogTitle><DialogFooter><DialogClose asChild><button data-confirm-close>Close</button></DialogClose></DialogFooter></DialogContent></Dialog>
  <Dialog open={task} onOpenChange={setTask}><TaskOverlay purpose="edit" data-editor><DialogTitle>Editor</DialogTitle>
   <TaskActions cancel={<Button data-cancel onClick={()=>setTask(false)}>Cancel</Button>} primary={<Button data-save type="submit" form="fixture-form">Save</Button>} dirty={dirty}/>
   <form id="fixture-form" onSubmit={event=>{event.preventDefault();setSaved('saved');setTask(false);}}><label>Name<input aria-label="Name" onChange={()=>setDirty(true)}/></label></form>
   <PopupButton label="Choice" value={value} choices={[{value:'first',label:'First',note:'Rich option'},{value:'second',label:'Second',note:'Another option'}]} onPick={setValue}/>
   <MultiPopupButton mark={{'data-multi-popup':true}} label="Multiple choices" value={multi} choices={[{value:'a',label:'Alpha',group:'Letters',note:'First letter'},{value:'b',label:'Beta',group:'Letters'},{value:'blocked',label:'Blocked',group:'Other',disabled:true}]} onPick={setMulti} actions={[{label:'Open detail action',run:()=>setPopupAction(value=>value+1)}]}/>
   <output data-popup-readout>{JSON.stringify({multi,popupAction})}</output>
   <DropdownMenu><DropdownMenuTrigger asChild><button data-rich-trigger>Rich menu</button></DropdownMenuTrigger><DropdownMenuContent><DropdownMenuCheckboxItem checked={checked} onCheckedChange={setChecked} onSelect={event=>event.preventDefault()}>Keep selected</DropdownMenuCheckboxItem></DropdownMenuContent></DropdownMenu>
   <Popover><PopoverTrigger asChild><button data-popover-trigger>Facts</button></PopoverTrigger><PopoverContent><span data-fact>Fact inside modal</span></PopoverContent></Popover>
  </TaskOverlay></Dialog>
  <Dialog open={selection} onOpenChange={setSelection}><TaskOverlay purpose="selection" data-selection><DialogTitle>Choices</DialogTitle><TaskActions close={<Button onClick={()=>setSelection(false)}>Close choices</Button>}/><input aria-label="Filter"/>{Array.from({length:50},(_,i)=><p key={i}>Candidate {i+1}</p>)}</TaskOverlay></Dialog>
 </main>;
}
createRoot(document.getElementById('root')!).render(<Fixture/>);
