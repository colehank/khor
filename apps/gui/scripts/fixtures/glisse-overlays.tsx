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
import {PopupButton} from '@/components/ui/popup-button';

function Fixture(){
 const [task,setTask]=useState(false),[selection,setSelection]=useState(false),[saved,setSaved]=useState(''),[dirty,setDirty]=useState(false),[value,setValue]=useState('first'),[checked,setChecked]=useState(false);
 const [searchOpen,setSearchOpen]=useState(false);
 useShortcuts({locked:false,go:()=>{},settings:()=>{},me:()=>{},doctor:()=>{},closePage:null,lock:null,find:()=>setSearchOpen(true),import:()=>{},toggleList:null,listFolded:false,order:[]});
 return <main style={{padding:30}}>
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
   <DropdownMenu><DropdownMenuTrigger asChild><button data-rich-trigger>Rich menu</button></DropdownMenuTrigger><DropdownMenuContent><DropdownMenuCheckboxItem checked={checked} onCheckedChange={setChecked} onSelect={event=>event.preventDefault()}>Keep selected</DropdownMenuCheckboxItem></DropdownMenuContent></DropdownMenu>
   <Popover><PopoverTrigger asChild><button data-popover-trigger>Facts</button></PopoverTrigger><PopoverContent><span data-fact>Fact inside modal</span></PopoverContent></Popover>
  </TaskOverlay></Dialog>
  <Dialog open={selection} onOpenChange={setSelection}><TaskOverlay purpose="selection" data-selection><DialogTitle>Choices</DialogTitle><TaskActions close={<Button onClick={()=>setSelection(false)}>Close choices</Button>}/><input aria-label="Filter"/>{Array.from({length:50},(_,i)=><p key={i}>Candidate {i+1}</p>)}</TaskOverlay></Dialog>
 </main>;
}
createRoot(document.getElementById('root')!).render(<Fixture/>);
