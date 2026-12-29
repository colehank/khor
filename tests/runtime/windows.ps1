# Windows PowerShell 5.1 on a private local drive. Run with freshly built Node
# and Host binaries. Every operation is via the real v1 loopback transport.
param(
    [Parameter(Mandatory)][string] $Node,
    [Parameter(Mandatory)][string] $HostBinary,
    [Parameter(Mandatory)][string] $Lab
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$Node = (Resolve-Path -LiteralPath $Node).Path
$HostBinary = (Resolve-Path -LiteralPath $HostBinary).Path
$Lab = (Resolve-Path -LiteralPath $Lab).Path
$Case = Join-Path $Lab ("runtime " + [guid]::NewGuid().ToString('N'))
$Root = Join-Path $Case 'private'
$Sid = [Security.Principal.WindowsIdentity]::GetCurrent().User
function Assert($Ok, [string]$Message) {
    if (!$Ok) { throw $Message }
}
function New-Root([string]$Path, [bool]$Broad = $false) {
    $acl = [Security.AccessControl.DirectorySecurity]::new()
    $acl.SetOwner($Sid)
    $acl.SetAccessRuleProtection($true,$false)
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
        $Sid,'FullControl','ContainerInherit,ObjectInherit','None','Allow'))
    if ($Broad) {
        # Only add a read ACE on a new empty test directory.
        $other = [Security.Principal.SecurityIdentifier]::new("S-1-5-18")
        $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
            $other,'Read','ContainerInherit,ObjectInherit','None','Allow'))
    }
    [IO.Directory]::CreateDirectory($Path,$acl) | Out-Null
}
function Start-Node([string]$Path) {
    Start-Process -FilePath $Node -ArgumentList @('serve',('"' + $Path + '"'),('"' + $HostBinary + '"')) -NoNewWindow -PassThru
}
function Stop-Owned($Proc) {
    if ($null -ne $Proc -and !$Proc.HasExited) {
        $Proc.Kill()
        Assert ($Proc.WaitForExit(3000)) "test process did not exit"
    }
}
function Start-Wire($Endpoint, $Op) {
    $payload = @{version=1; cookie=$Endpoint.cookie; op=$Op} | ConvertTo-Json -Depth 12 -Compress
    $bytes = [Text.Encoding]::UTF8.GetBytes($payload)
    $client = [Net.Sockets.TcpClient]::new()
    try {
        $client.ReceiveTimeout = 3000
        $client.SendTimeout = 2000
        $client.Connect([Net.IPAddress]::Loopback, [int]$Endpoint.port)
        $stream = $client.GetStream()
        $header = [BitConverter]::GetBytes([Net.IPAddress]::HostToNetworkOrder([int]$bytes.Length))
        $stream.Write($header,0,4)
        $stream.Write($bytes,0,$bytes.Length)
        return $client
    } catch {
        $client.Dispose()
        throw
    }
}
function Receive-Wire($client) {
    try {
        $reader = [IO.BinaryReader]::new($client.GetStream())
        $size = [Net.IPAddress]::NetworkToHostOrder($reader.ReadInt32())
        Assert ($size -gt 0 -and $size -le 262144) "invalid reply frame length"
        $replyBytes = $reader.ReadBytes($size)
        Assert ($replyBytes.Length -eq $size) "short reply frame"
        [Text.Encoding]::UTF8.GetString($replyBytes) | ConvertFrom-Json
    } finally { $client.Dispose() }
}
function Invoke-Wire($Endpoint, $Op) {
    Receive-Wire (Start-Wire $Endpoint $Op)
}
function Request($Op) {
    $reply = Invoke-Wire $Endpoint $Op
    Assert $reply.ok "operation failed: $($Op.Keys)"
    $reply.value
}
function Denied($Op) {
    Assert (!(Invoke-Wire $Endpoint $Op).ok) "unexpected success: $($Op.Keys)"
}
function Inspect-Owned($Id, $Image) {
    $proc = Get-Process -Id $Id
    $null = $proc.Handle
    Assert ($proc.Path -eq $Image -and $proc.StartTime -ge $Server.StartTime) "unexpected child"
    $proc
}
function Wait-Node($Proc) {
    $file = Join-Path $Root 'node.json'
    for ($i=0; $i -lt 100; $i++) {
        Assert (!$Proc.HasExited) "node exited early"
        if (Test-Path -LiteralPath $file) {
            $ep = [IO.File]::ReadAllText($file) | ConvertFrom-Json
            if ($ep.pid -eq $Proc.Id -and (Invoke-Wire $ep 'Ping').ok) { return $ep }
        }
        Start-Sleep -Milliseconds 30
    }
    throw "node did not become ready"
}
function Read-Terminal {
    $out = Request @{Read=($Target + @{cursor=0})}
    [Text.Encoding]::UTF8.GetString([byte[]]$out.bytes)
}
function Wait-Text([string]$Marker) {
    for ($i=0; $i -lt 100; $i++) {
        $text = Read-Terminal
        if ($text.Contains($Marker)) { return }
        Start-Sleep -Milliseconds 30
    }
    throw "terminal did not emit marker (length $($text.Length), unanswered cursor query $($text.Contains([char]27+'[6n')))"
}

New-Root $Case
New-Root $Root
$Server = $null
$HostProc = $null
$ShellProc = $null
try {
    $broad = Join-Path $Case 'broad'
    New-Root $broad $true
    $Server = Start-Node $broad
    Assert ($Server.WaitForExit(3000) -and $Server.ExitCode -ne 0) "broad ACL accepted"
    Assert (!(Test-Path -LiteralPath "$broad\node.lock")) "wrote to non-private root"
    $inherited = Join-Path $Case 'inherited'
    [IO.Directory]::CreateDirectory($inherited) | Out-Null
    $Server = Start-Node $inherited
    Assert ($Server.WaitForExit(3000) -and $Server.ExitCode -ne 0) "implicit root trust accepted"
    Assert (!(Test-Path -LiteralPath "$inherited\node.lock")) "wrote to implicit root"
    $junction = Join-Path $Case 'link'
    New-Item -ItemType Junction -Path $junction -Target $Root | Out-Null
    $Server = Start-Node $junction
    Assert ($Server.WaitForExit(3000) -and $Server.ExitCode -ne 0) "junction accepted"
    Assert (!(Test-Path -LiteralPath "$Root\node.lock")) "wrote through junction"
    $Server = Start-Node $Root
    $Endpoint = Wait-Node $Server
    $contender = Start-Node $Root
    try {
        Assert ($contender.WaitForExit(4000)) "duplicate node did not yield"
        Assert ((Invoke-Wire $Endpoint 'Ping').value.pid -eq $Server.Id) "original node displaced"
        $current = [IO.File]::ReadAllText((Join-Path $Root 'node.json')) | ConvertFrom-Json
        Assert ($current.pid -eq $Server.Id -and $current.cookie -eq $Endpoint.cookie) "endpoint replaced"
    } finally { Stop-Owned $contender }
    Assert (!(Invoke-Wire @{cookie='wrong'; port=$Endpoint.port} 'Ping').ok) "wrong cookie accepted"
    Assert (!(Invoke-Wire $Endpoint @{CreateReceipt=@{request='NUL'}}).ok) "DOS device ID accepted"
    Denied @{Create=@{request='missing';cwd=$Case;program='cmd.exe';args=@()}}
    $unsupported = @(
        @{NativeCreate=@{start=@{request='native';cwd=$Case;program=$env:ComSpec;args=@('/d','/q')};home=$Case}},
        @{NativeCreateReceipt=@{request='native'}},
        @{NativeRead=@{session='unused';generation='unused';native_id='unused';cursor=0}},
        @{CliObservationInfo=@{session='unused';generation='unused'}}
    )
    foreach ($op in $unsupported) {
        $denial = Invoke-Wire $Endpoint $op
        Assert (!$denial.ok -and $denial.value -eq 'native ACP and CLI observation require Unix') 'unsupported profile not denied'
    }
    Assert (@(Get-ChildItem -LiteralPath "$Root\sessions").Count -eq 0) 'unsupported operation created session'
    Write-Output "PASS private root, ACL, junction, reserved ID, executable scope and cookie"
    $start = @{request='case-1';cwd=$Case;program=$env:ComSpec;args=@('/d','/q')}
    $first = Request @{Create=$start}
    $Target = @{session=$first.id; generation=$first.generation}
    $HostProc = Inspect-Owned $first.host_pid $HostBinary
    $ShellProc = Inspect-Owned $first.shell_pid $env:ComSpec
    $record = Join-Path $Root ("sessions\" + $first.id + "\session.json")
    $bound = [IO.File]::ReadAllText($record) | ConvertFrom-Json
    Assert (!(Invoke-Wire @{cookie='wrong'; port=$bound.endpoint.port} @{End=$Target}).ok) "wrong host cookie accepted"
    # Make a private record read-only to this SID. Lookup must reject
    # without automatically changing it or granting access to anyone else.
    $acl = Get-Acl -LiteralPath $record
    $acl.SetAccessRuleProtection($true,$false)
    $acl.SetAccessRule([Security.AccessControl.FileSystemAccessRule]::new($Sid,'Read','Allow'))
    Set-Acl -LiteralPath $record -AclObject $acl
    Denied @{Read=($Target + @{cursor=0})}
    Assert ((Get-Acl -LiteralPath $record).Access[0].FileSystemRights -ne 'FullControl') "silently repaired permissions"
    $acl.SetAccessRule([Security.AccessControl.FileSystemAccessRule]::new($Sid,'FullControl','Allow'))
    Set-Acl -LiteralPath $record -AclObject $acl
    Denied @{Create=@{request=$start.request;cwd=$Case;program=$env:ComSpec;args=@('/d')}}
    Assert ((Request @{CreateReceipt=@{request=$start.request}}).state -eq 'confirmed') "create not confirmed"
    Denied @{Read=@{session=$first.id;generation='wrong';cursor=0}}
    $info = Request @{TerminalInfo=$Target}
    $claim = Request @{AcquireController=($Target + @{epoch=$info.controller_epoch; controller='this-owner'})}
    $proof = @{epoch=$claim.epoch; token='this-owner'}
    $resize = @{columns=103; rows=31}
    Denied @{ResizeTerminal=($Target + $resize + @{proof=@{epoch=$claim.epoch;token='wrong'}})}
    $geometry = Request @{ResizeTerminal=($Target + $resize + @{proof=$proof})}
    Assert ($geometry.columns -eq 103 -and $geometry.rows -eq 31) "ConPTY resize failed"
    $null = Request @{ReleaseController=($Target + @{proof=$proof})}
    Denied @{ResizeTerminal=($Target + $resize + @{proof=$proof})}
    Write-Output "PASS native shell, generation, controller and resize"
    $cmd = "set KHOR_RETAINED=survived" + [char]13 + "echo once>>evidence.txt" + [char]13
    $inputOp = @{Input=($Target + @{request='1';bytes=[int[]][Text.Encoding]::ASCII.GetBytes($cmd)})}
    $null = Request $inputOp
    for ($i=0; $i -lt 100; $i++) {
        if (Test-Path -LiteralPath "$Case\evidence.txt") {break}
        Start-Sleep -Milliseconds 30
    }
    if (!(Test-Path -LiteralPath "$Case\evidence.txt")) {
        $out = Read-Terminal
        throw "no command effect (output length $($out.Length), unhandled initial DSR $($out.StartsWith([char]27+'[6n')))"
    }
    Stop-Owned $Server
    $Server = Start-Node $Root
    $old = $Endpoint
    $Endpoint = Wait-Node $Server
    Assert ($Endpoint.cookie -ne $old.cookie) "node cookie was reused"
    $again = Request @{Create=$start}
    Assert ($first.id -eq $again.id -and $first.generation -eq $again.generation -and
            $HostProc.Id -eq $again.host_pid -and $ShellProc.Id -eq $again.shell_pid -and
            !$ShellProc.HasExited -and !$HostProc.HasExited) "shell replaced on reconnect"
    Assert (!(Invoke-Wire @{cookie=$old.cookie; port=$Endpoint.port} 'Ping').ok) "old cookie accepted by new node"
    $null = Request $inputOp
    Denied @{Input=($Target + @{request='1';bytes=@(65,13)})}
    $readers = @()
    try {
        # Eight real sockets with replies outstanding across live foreground input.
        for ($i=0; $i -lt 8; $i++) {
            $readers += Start-Wire $Endpoint @{Read=($Target + @{cursor=0})}
        }
        $null = Request @{Input=($Target + @{request='2';bytes=[int[]][Text.Encoding]::ASCII.GetBytes("echo VALUE-%KHOR_RETAINED%" + [char]13)})}
        foreach ($r in $readers) {
            $reply = Receive-Wire $r
            Assert ($reply.ok -and !$reply.value.exited) "lost live reader"
        }
    } finally { foreach ($r in $readers) { $r.Dispose() } }
    Wait-Text "VALUE-survived"
    Assert ([IO.File]::ReadAllLines("$Case\evidence.txt").Length -eq 1) "duplicate input was replayed"
    Write-Output "PASS node termination, retained environment, eight outstanding reads and idempotent input"
    $null = Request @{End=$Target}
    Assert ($HostProc.WaitForExit(4000) -and $ShellProc.HasExited) "End did not reap shell"
    $history = Request @{History=@{session=$first.id}}
    Assert ($history.output.exited -and (Read-Terminal).Contains("VALUE-survived")) "missing final output"
    $receipt = Request @{Receipt=($Target + @{request='1'})}
    Assert ($receipt.state -eq 'delivered') "missing retained receipt"
    Assert (!(Read-Terminal).StartsWith([char]27+'[6n')) "startup query leaked to viewer"
    Get-ChildItem -LiteralPath $Root -Recurse | ForEach-Object {
        $a = Get-Acl -LiteralPath $_.FullName
        Assert ($a.Access.Count -eq 1 -and $a.GetOwner([Security.Principal.SecurityIdentifier]) -eq $Sid -and
                $a.Access[0].IdentityReference.Translate([Security.Principal.SecurityIdentifier]) -eq $Sid) "non-private artifact"
    }
    Write-Output "PASS end, retained output and receipt, current-user-only artifacts"

    # A natural exit must retain the final input receipt as well as every
    # output block, independent of any explicit End or running Host.
    $natural = Request @{Create=@{request='case-natural';cwd=$Case;program=$env:ComSpec;args=@('/d','/q')}}
    $Target = @{session=$natural.id; generation=$natural.generation}
    $HostProc = Inspect-Owned $natural.host_pid $HostBinary
    $ShellProc = Inspect-Owned $natural.shell_pid $env:ComSpec
    # Put the marker only in file content so ConPTY's echo and terminal
    # title escape sequences cannot masquerade as the actual command output.
    [IO.File]::WriteAllText("$Case\tail.txt", "FINAL-natural`r`n", [Text.Encoding]::ASCII)
    $cmd = 'for /L %i in (1,1,650) do @echo %i-abcdefghijklmnopqrstuvwxyz0123456789' + [char]13 +
           'type tail.txt&exit' + [char]13
    $bytes = [Text.Encoding]::ASCII.GetBytes($cmd)
    $initial = Request @{Input=($Target + @{request='1';bytes=[int[]]$bytes})}
    Assert ($initial.state -in @('unknown','delivered')) "input was not accepted"
    Assert ($HostProc.WaitForExit(8000) -and $ShellProc.HasExited) "natural exit did not reap shell and Host"
    $receipt = Request @{Receipt=($Target + @{request='1'})}
    $hash = [Security.Cryptography.SHA256]::Create()
    try { $digest = [BitConverter]::ToString($hash.ComputeHash($bytes)).Replace('-','').ToLowerInvariant() }
    finally { $hash.Dispose() }
    Assert ($receipt.state -eq 'delivered' -and $receipt.generation -eq $natural.generation -and
            $receipt.digest -eq $digest) "final input receipt not retained"
    $cursor = 0
    $chunks = 0
    $text = ''
    do {
        $part = Request @{Read=($Target + @{cursor=$cursor})}
        Assert (!$part.gap -and $part.start -eq $cursor -and $part.next -gt $cursor) "final read stalled"
        $text += [Text.Encoding]::UTF8.GetString([byte[]]$part.bytes)
        $cursor = $part.next
        $chunks++
    } until ($part.exited -or $chunks -ge 10)
    Assert ($part.exited -and $chunks -ge 2 -and
            ([regex]::Matches($text,'FINAL-natural')).Count -eq 1) "premature final EOF or missing unique tail"
    Write-Output "PASS natural exit, original input receipt, $chunks persisted output blocks"
} finally {
    Stop-Owned $Server
    Stop-Owned $ShellProc
    Stop-Owned $HostProc
}
