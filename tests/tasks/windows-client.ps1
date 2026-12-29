# Windows PowerShell 5.1. Pair stdin/stdout with windows-host.py, never move a key.
param(
    [Parameter(Mandatory)][string] $Bin,
    [Parameter(Mandatory)][string] $Parent,
    [string] $Relay,
    [switch] $Mailbox,
    [switch] $LocalOnly
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$Nonce = [guid]::NewGuid().ToString('N')
$Case = Join-Path (Resolve-Path -LiteralPath $Parent).Path ('win client ' + $Nonce)
if ($LocalOnly) {
    # Never allow an accidental connection to a real relay in the offline gate.
    $Relay = 'https://relay.invalid/'
} elseif (!$Relay) {
    throw 'Real-network acceptance requires an explicit relay'
}
$Bin = (Resolve-Path -LiteralPath $Bin).Path
$Task = Join-Path $Bin 'khor-task.exe'
$Peer = Join-Path $Bin 'khor-peer.exe'
$Data = Join-Path $Case 'client'
$Other = Join-Path $Case 'observer'
$Network = Join-Path $Data 'network.json'
$Sid = [Security.Principal.WindowsIdentity]::GetCurrent().User
$Utf8 = [Text.UTF8Encoding]::new($false)
function Assert($Ok, [string]$Message) {
    if (!$Ok) { throw $Message }
}
function New-Root($Path, $Broad = $false) {
    $acl = [Security.AccessControl.DirectorySecurity]::new()
    $acl.SetOwner($Sid)
    $acl.SetAccessRuleProtection($true,$false)
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
        $Sid,'FullControl','ContainerInherit,ObjectInherit','None','Allow'))
    if ($Broad) {
        $system = [Security.Principal.SecurityIdentifier]::new('S-1-5-18')
        $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
            $system,'Read','ContainerInherit,ObjectInherit','None','Allow'))
    }
    [IO.Directory]::CreateDirectory($Path,$acl) | Out-Null
}
function Json($Value) { ConvertTo-Json -Compress -Depth 12 -InputObject $Value }
function Write-Private($Path, $Value) {
    [IO.File]::WriteAllText($Path,(Json $Value),$Utf8)
    $acl = Get-Acl -LiteralPath $Path
    $acl.SetOwner($Sid)
    Set-Acl -LiteralPath $Path -AclObject $acl
}
function Start-Test($Exe, $Arguments) {
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $Exe
    $start.Arguments = (($Arguments | ForEach-Object { '"' + $_.Replace('"','\"') + '"' }) -join ' ')
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    [Diagnostics.Process]::Start($start)
}
function Stop-Test($Proc) {
    if ($null -ne $Proc) {
        if (!$Proc.HasExited) {
            $Proc.Kill()
            Assert ($Proc.WaitForExit(5000)) 'test client did not exit'
        }
        $Proc.Dispose()
    }
}
function Run($Exe, $Arguments, $ExpectedError = '') {
    $p = Start-Test $Exe $Arguments
    try {
        $p.StandardInput.Close()
        $out = $p.StandardOutput.ReadToEndAsync()
        $err = $p.StandardError.ReadToEndAsync()
        Assert ($p.WaitForExit(25000)) 'command timeout'
        if ($ExpectedError) {
            Assert ($p.ExitCode -ne 0 -and $err.Result.Contains($ExpectedError)) "expected refusal $ExpectedError, got $($err.Result)"
        } else {
            Assert ($p.ExitCode -eq 0) "command failed $($err.Result)"
            $out.Result | ConvertFrom-Json
        }
    } finally { Stop-Test $p }
}
function Control($Value) {
    if ($Mailbox) { $Value.nonce = $Nonce }
    [Console]::WriteLine((Json $Value))
    [Console]::Out.Flush()
    if ($Mailbox) {
        # Windows OpenSSH may not deliver stdin to the PowerShell console.
        $file = Join-Path $Case 'host.json'
        $watch = [Diagnostics.Stopwatch]::StartNew()
        while (![IO.File]::Exists($file)) {
            Assert ($watch.Elapsed.TotalSeconds -lt 45) 'host control timeout'
            Start-Sleep -Milliseconds 100
        }
        $line = [IO.File]::ReadAllText($file)
        [IO.File]::Delete($file)
    } else {
        $line = [Console]::ReadLine()
    }
    Assert ($line -and $line.Length -lt 2048) 'host control unavailable'
    $line | ConvertFrom-Json
}
function Call($Operation, $Client=$Data, $ExpectedError='') {
    $file = Join-Path $Client 'action.json'
    Write-Private $file $Operation
    Run $Task @('--network',$Network,'call',$Client,'relay',$Gateway.node,'relay',$file) $ExpectedError
}
function Confirm($Operation) {
    $reply = Call $Operation
    Assert ($reply.state -eq 'confirmed') "operation $($Operation.op) returned $($reply.state)"
    $reply.value
}
function Receive($Proc) {
    $line = $Proc.StandardOutput.ReadLineAsync()
    Assert ($line.Wait(25000)) 'terminal timeout'
    if (!$line.Result) {
        Assert ($Proc.WaitForExit(3000)) 'terminal closed without exiting'
        throw "unexpected EOF $($Proc.StandardError.ReadToEnd())"
    }
    $line.Result | ConvertFrom-Json
}
function Attach($Mode) {
    Start-Test $Task @('--network',$Network,'terminal',$Data,'relay',$Gateway.node,'relay',(Json $Ref),'win-view',$Mode)
}
function Check-Attached($Proc, $Recovery) {
    $reply = Receive $Proc
    Assert ($reply.ok -and $reply.value.recovery -eq $Recovery) "terminal $Recovery failed"
    $ctx = $reply.value.task_context
    Assert ($ctx.node -eq $Gateway.node -and $ctx.session -eq $Gateway.session -and
        $ctx.generation -eq $Gateway.generation -and $ctx.task.task -eq $Ref.task -and
        $reply.value.session.shell_pid -eq $Gateway.shell_pid) 'changed terminal or Task identity'
}
function Act($Proc, $Command) {
    $Proc.StandardInput.WriteLine((Json $Command))
    Receive $Proc
}
function Input-Command($Token, $Text) {
    @{op='input'; request=$Token; bytes=[int[]]$Utf8.GetBytes($Text + [char]10)}
}

New-Root $Case
try {
    New-Root $Data
    New-Root $Other
    New-Root "$Case\broad" $true
    Run $Peer @('init',"$Case\broad") 'single full-control ACE'
    $id = (Run $Peer @('init',$Data)).id
    $otherId = (Run $Peer @('init',$Other)).id
    Assert ($id -ne $otherId -and (Run $Peer @('id',$Data)).id -eq $id) 'identity not stable'
    Run $Peer @('serve',$Data,'relay') 'Windows client supports'
    Run $Task @('admin',$Data,'action') 'Windows client supports'
    Run $Task @('serve',$Data,'relay') 'Windows client supports'
    $localTaskRef = Json @{node=$otherId;store='store';task='task'}
    Run $Task @('takeover',$Data,'relay',$otherId,'relay',$localTaskRef,'run') 'Windows client supports'
    Run $Task @('result',$Data,'relay',$otherId,'relay',$localTaskRef) 'Windows client supports'
    Run $Task @('result',$Data,'relay',$id,'relay',$localTaskRef,'run') 'task execution device mismatch'
    Run $Task @('result',$Data,'relay',$otherId,'relay',$localTaskRef,'run','8') 'invalid artifact index'
    Write-Private $Network @{mode='relay_only'; relay_url=$Relay}
    $link = Join-Path $Data 'linked-config'
    New-Item -ItemType HardLink -Path $link -Target $Network | Out-Null
    Run $Task @('--network',$Network,'init',$Data) 'linked private record'
    Remove-Item -LiteralPath $link -Force
    Run $Task @('--network',$Network,'init',$Data) 'Windows client supports'
    $Gateway = @{node=$otherId}
    Call @{op='submit'; request='forbidden'; store='test'; definition=@{goal='scope'}} $Data 'only terminal task'
    Call @{op='run'; task=@{node=$otherId;store='store';task='task'}; run='run'} $Data 'only terminal task'
    Assert (Run $Peer @('pair',$Data,$otherId)).paired 'private pairing failed'
    Assert ((Run $Peer @('revoke',$Data,$otherId)).paired -eq $false) 'private revocation failed'
    if ($LocalOnly) { Json @{private_controls=$true}; return }

    $Gateway = Control @{client=$id; other=$otherId}
    foreach ($device in @($Data,$Other)) {
        Assert (Run $Peer @('pair',$device,$Gateway.node)).paired 'pair failed'
    }
    $store = (Confirm @{op='info'}).identity.generation
    $submitted = Confirm @{op='submit'; request='win-task'; store=$store; definition=@{
        goal='resume one existing Linux shell'; execution=@{node=$Gateway.node; capability='terminal'}}}
    $Ref = $submitted.progress.task
    $binding = @{task=$Ref; revision=1; node=$Gateway.node; session=$Gateway.session; generation=$Gateway.generation}
    $stale = $binding.Clone()
    $stale.generation = 'obsolete-generation'
    Assert ((Call @{op='bind_session'; binding=$stale}).state -eq 'denied') 'invalid generation accepted'
    $bound = Confirm @{op='bind_session'; binding=$binding}
    Assert ($bound.generation -eq $Gateway.generation) 'binding failed'
    Assert ((Call @{op='session'; task=$Ref} $Other).state -eq 'denied') 'observer inherited Task access'
    $first = Attach 'write'
    try {
        Check-Attached $first 'attached'
        Assert (Act $first (Input-Command '100' 'printf X >> task-artifact')).ok 'write failed'
    } finally { Stop-Test $first }
    Assert ((Confirm @{op='lookup'; request='win-task'}).task.task -eq $Ref.task) 'Task lookup changed'
    $second = Attach 'resume'
    try {
        Check-Attached $second 'resumed'
        $receipt = Act $second @{op='receipt'; request='100'}
        Assert ($receipt.ok -and $receipt.value.state -eq 'delivered') 'original receipt unavailable'
        Assert ((Control @{step='revoke'}).step -eq 'revoked') 'missing revoke'
        Assert ((Act $second (Input-Command '101' 'printf Z >> task-artifact')).ok -eq $false) 'revoked input accepted'
    } finally { Stop-Test $second }
    Assert ((Call @{op='session'; task=$Ref}).state -eq 'denied') 'revoked Task still visible'
    Assert ((Control @{step='readonly'}).step -eq 'readonly') 'missing read-only grant'
    $denied = Attach 'resume'
    try {
        Assert ((Receive $denied).state -eq 'denied') 'resume after downgrade succeeded'
    } finally { Stop-Test $denied }
    $read = Attach 'read'
    try {
        Check-Attached $read 'attached'
        Assert (Act $read @{op='read'; cursor=0}).ok 'read-only view failed'
        $read.StandardInput.WriteLine((Json (Input-Command '102' 'printf Z >> task-artifact')))
        Assert ($read.WaitForExit(10000) -and $read.ExitCode -ne 0 -and
            $read.StandardError.ReadToEnd().Contains('view is not writable')) 'read-only input did not fail closed'
    } finally { Stop-Test $read }
    $result = Control @{step='finish'}
    Assert ($result.passed -and $result.shell_pid -eq $Gateway.shell_pid -and $result.inputs_once -eq 1) 'host verification failed'
    Json @{passed=$true; same_pid=$result.shell_pid; original_receipt='delivered'; after_revoke='denied'; observer='denied'; relay_only=$true}
} finally {
    Remove-Item -Recurse -LiteralPath $Case -Force
}
