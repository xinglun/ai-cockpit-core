param(
 [Parameter(Mandatory)][ValidateSet(11,12)][int]$Role,
 [string]$Harness,
 [ValidatePattern('^[0-9a-f]{64}$')][string]$HarnessHash,
 [string]$Cargo,
 [ValidatePattern('^[0-9a-f]{64}$')][string]$CargoHash,
 [string]$NativeTarget,
 [switch]$LocalControl,
 [AllowEmptyCollection()][string[]]$Selected=@(),
 [Parameter(Mandatory)][string]$Work,
 [Parameter(Mandatory)][string]$Scratch,
 [ValidateRange(1,4500)][int]$Budget=4500
)
$ErrorActionPreference='Stop'
if($Selected.Count -eq 0){
 if(!$LocalControl){throw 'missing-stock-selection'}
 $groups=@('lifecycle::','contract_amendment::','archived_reopen::')
 $Selected=if($Role -eq 11){$groups}else{@($groups | ForEach-Object {'--skip';$_})}
}
$selectors=$Selected
$timer=[Diagnostics.Stopwatch]::StartNew()
$open=[Collections.Generic.List[int]]::new()
function Phase([int]$Id,[string]$Edge,[string]$State) {
 if($Edge -ceq 'in'){$open.Add($Id)}else{$null=$open.Remove($Id)}
 [Console]::Out.WriteLine("windows_repo_lib_v1 role=$Role phase=$Id edge=$Edge state=$State elapsed_ms=$($timer.ElapsedMilliseconds)"); [Console]::Out.Flush()
}
function Assert-Image {
 $item=Get-Item -LiteralPath $Harness -Force
 if($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
    (Get-FileHash -LiteralPath $Harness -Algorithm SHA256).Hash.ToLowerInvariant() -cne $HarnessHash){throw 'image-fence'}
}
function Invoke-Child([int]$Base,[string[]]$Argv,[string]$Image=$Harness){
 Phase $Base in entered
 $p=[Diagnostics.Process]::new()
 $started=$false
 try {
   $p.StartInfo.FileName=$Image
   $p.StartInfo.WorkingDirectory=$Work
   $p.StartInfo.UseShellExecute=$false
   $p.StartInfo.RedirectStandardOutput=$true
   $p.StartInfo.RedirectStandardError=$true
   foreach($a in $Argv){$p.StartInfo.ArgumentList.Add($a)}
   Phase ($Base+1) in entered
   if(!$p.Start()){throw 'spawn'}
   $started=$true
   Phase ($Base+1) out returned
   Phase ($Base+2) in entered
   Phase ($Base+3) in entered
   $flows=@(
     @{reader=$p.StandardOutput;buf=[char[]]::new(4096);limit=1048576;sink=[Text.StringBuilder]::new();eof=$false;read=$null;over=$false},
     @{reader=$p.StandardError;buf=[char[]]::new(4096);limit=0;sink=[Text.StringBuilder]::new();eof=$false;read=$null;over=$false}
   )
   foreach($f in $flows){$f.read=$f.reader.ReadAsync($f.buf,0,$f.buf.Length)}
   Phase ($Base+4) in entered
   $exit=$null
   while($timer.ElapsedMilliseconds -lt $Budget*1000){
     for($i=0;$i -lt 2;$i++){
       $f=$flows[$i]
       if($f.eof -or !$f.read.IsCompleted){continue}
       if(!$f.read.IsCompletedSuccessfully){throw 'stream-fault'}
       $len=$f.read.Result
       if($len -eq 0){$f.eof=$true;Phase ($Base+2+$i) out eof;continue}
       if($i -eq 0){
         $take=[Math]::Min($len,$f.limit-$f.sink.Length)
         $null=$f.sink.Append($f.buf,0,$take)
         if($take -lt $len){$f.over=$true}
       }
       $f.read=$f.reader.ReadAsync($f.buf,0,$f.buf.Length)
     }
     if($null -eq $exit -and $p.HasExited){$exit=$p.ExitCode;Phase ($Base+4) out returned}
     if($null -ne $exit -and $flows[0].eof -and $flows[1].eof){
       if($flows[0].over){Phase ($Base+6) in entered;Phase ($Base+6) out capture_pressure;throw 'capture-pressure'}
       Phase $Base out returned
       return @{exit=$exit;stdout=$flows[0].sink.ToString()}
     }
     if(($flows[0].eof -or !$flows[0].read.IsCompleted) -and ($flows[1].eof -or !$flows[1].read.IsCompleted)){Start-Sleep -Milliseconds 10}
   }
   throw 'deadline'
 } finally {
   Phase ($Base+5) in entered
   try {
      if($started -and !$p.HasExited){$p.Kill(); if(!$p.WaitForExit(2000)){throw 'direct-reap'}}
      $p.Dispose()
   } catch {Phase ($Base+5) out uncertain;throw}
   Phase ($Base+5) out direct_closed
 }
}
function Read-WindowsSeparatorEvidence([string]$Raw,[string]$Full) {
 if($Raw -cnotmatch '^[A-Za-z]:[\\/].+' -or $Full -cnotmatch '^[A-Za-z]:\\.+'){return 'artifact_path_prefix_shape'}
 $mapped=$Raw.Replace([char]47,[char]92)
 if(!$Raw.Contains([char]47)){return 'artifact_path_other_spelling'}
 foreach($part in $mapped.Substring(3).Split([char]92)){
    if(!$part -or $part -ceq '.' -or $part -ceq '..' -or
       $part.EndsWith('.') -or $part.EndsWith(' ') -or
       $part -match '[\x00-\x1f:<>"|?*]'){return 'artifact_path_component_shape'}
 }
 if(![string]::Equals($mapped,$Full,[StringComparison]::Ordinal)){return 'artifact_path_other_spelling'}
 return 'artifact_path_windows_separators'
}
function Read-Artifact([string]$Json,[string]$Root) {
 $output=$null;$finished=$false
 if(!$Json.EndsWith("`n")){throw 'artifact-torn'}
 $targetSource=[IO.Path]::Combine($Work,'crates','cockpit-repository','src','lib.rs')
 $manifest=[IO.Path]::Combine($Work,'crates','cockpit-repository','Cargo.toml')
 foreach($row in ($Json.TrimEnd("`n") -split '\r?\n')){
   try {$x=ConvertFrom-Json -AsHashtable -InputObject $row -Depth 32} catch {throw 'artifact-json'}
   if($finished -or $x -isnot [Collections.IDictionary]){throw 'artifact-trailing'}
   switch -CaseSensitive ($x.reason) {
     'build-finished' {if($x.success -isnot [bool] -or !$x.success){throw 'artifact-footer'};$finished=$true}
     'compiler-message' {if($x.message.level -cin @('warning','error')){throw 'artifact-diagnostic'}}
     'build-script-executed' {}
     'compiler-artifact' {
       if($x.target.name -cne 'cockpit_repository' -or $x.profile.test -isnot [bool] -or !$x.profile.test){continue}
       $comparison=if($IsWindows){[StringComparison]::OrdinalIgnoreCase}else{[StringComparison]::Ordinal}
       if($null -ne $output){throw 'artifact-duplicate'}
       if(($x.target.kind -join ',') -cne 'lib'){throw 'artifact-target-kind'}
       if(![string]::Equals($x.target.src_path,$targetSource,$comparison)){throw 'artifact-source-path'}
       if(![string]::Equals($x.manifest_path,$manifest,$comparison)){throw 'artifact-manifest-path'}
       if($x.executable -isnot [string] -or ![IO.Path]::IsPathFullyQualified($x.executable)){throw 'artifact-executable-type'}
       try {$full=[IO.Path]::GetFullPath($x.executable)} catch {throw 'artifact-path-normalize-io'}
       if($full -cne $x.executable){
         if(!$IsWindows){throw 'artifact-path-noncanonical'}
         $pathEvidence=Read-WindowsSeparatorEvidence $x.executable $full
         switch -CaseSensitive ($pathEvidence) {
           'artifact_path_windows_separators' {Phase 94 in entered;Phase 94 out artifact_path_windows_separators}
           'artifact_path_prefix_shape' {throw 'artifact-path-prefix-shape'}
           'artifact_path_component_shape' {throw 'artifact-path-component-shape'}
           'artifact_path_other_spelling' {throw 'artifact-path-other-spelling'}
           default {throw 'artifact-path-noncanonical'}
         }
       }
       if(!$full.StartsWith($Root+[IO.Path]::DirectorySeparatorChar,$comparison)){throw 'artifact-root-escape'}
       try {$item=Get-Item -LiteralPath $full -Force} catch {throw 'artifact-stat-io'}
       if($item.PSIsContainer){throw 'artifact-file'}
       for($entry=$item;$null -ne $entry;$entry=$entry.Parent){
          if($entry.Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'artifact-link'}
          if([string]::Equals($entry.FullName,$Root,$comparison)){break}
          if($entry -is [IO.FileInfo]){$entry=$entry.Directory;if([string]::Equals($entry.FullName,$Root,$comparison)){break};if($entry.Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'artifact-link'}}
       }
       if(!$LocalControl){
         if(!$IsWindows -or $item.Extension -cne '.exe'){throw 'artifact-native'}
         try {$fh=$item.OpenRead()} catch {throw 'artifact-pe-open-io'}
         try{
           $bin=[IO.BinaryReader]::new($fh)
           try {$mz=$bin.ReadUInt16()}catch{throw 'artifact-mz-read-io'}
           if($mz -ne 0x5a4d){throw 'artifact-mz'}
           try {$fh.Position=0x3c;$pe=$bin.ReadUInt32()}catch{throw 'artifact-pe-offset-io'}
           if($pe -lt 0x40 -or $pe -gt $fh.Length-6){throw 'artifact-pe-offset'}
           try {$fh.Position=$pe;$signature=$bin.ReadUInt32()}catch{throw 'artifact-pe-header-io'}
           if($signature -ne 0x4550){throw 'artifact-pe-signature'}
           try {$machine=$bin.ReadUInt16()}catch{throw 'artifact-pe-machine-io'}
           if($machine -ne 0x8664){throw 'artifact-pe-machine'}
         }finally{$fh.Dispose()}
       }
       $output=$full
     }
     default {throw 'artifact-kind'}
   }
 }
 if(!$finished -or !$output){throw 'artifact-missing'}
 return $output
}
function Read-Names([string]$List) {
 $set=[Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
 foreach($line in ($List -split '\r?\n')){
   if(!$line){continue}
   if($line -cnotmatch '^(?<name>[A-Za-z0-9_][A-Za-z0-9_:]{0,511}): test$' -or !$set.Add($Matches.name)){throw 'list-row'}
 }
 if($set.Count -eq 0){throw 'list-empty'}
 return ,$set
}
 $verdict=$null
try {
 Phase 10 in entered
 $s=Get-Item -LiteralPath $Scratch -Force
 if(!$s.PSIsContainer -or ($s.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'scratch-fence'}
 if($Cargo){
   if(!$NativeTarget -or (!$LocalControl -and $NativeTarget -cne 'x86_64-pc-windows-msvc')){throw 'target-fence'}
   $cargoItem=Get-Item -LiteralPath $Cargo -Force
   if($cargoItem.PSIsContainer -or ($cargoItem.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
       (Get-FileHash -LiteralPath $Cargo -Algorithm SHA256).Hash.ToLowerInvariant() -cne $CargoHash){throw 'cargo-fence'}
   $root=[IO.Path]::GetFullPath([IO.Path]::Combine($Scratch,'build'))
   $null=[IO.Directory]::CreateDirectory($root)
   $env:CARGO_TARGET_DIR=$root
   Phase 10 out returned
   $build=Invoke-Child 80 @('test','--locked','-p','cockpit-repository','--lib','--no-run','--message-format=json','--target',$NativeTarget) $Cargo
   Phase 90 in entered
   Phase 91 in entered
   [Console]::Out.WriteLine("windows_repo_lib_prebuild_v1 role=$Role exit=$([int]$build.exit)")
   [Console]::Out.Flush()
   if($build.exit -ne 0){Phase 91 out build_nonzero;throw 'build-exit'}
   Phase 91 out returned
   Phase 92 in entered
   try {$Harness=Read-Artifact $build.stdout $root} catch {
      $tag=switch -CaseSensitive ($_.Exception.Message) {
        'artifact-diagnostic' {'artifact_diagnostic'}
        'artifact-duplicate' {'artifact_duplicate'}
        'artifact-executable-type' {'artifact_executable_type'}
        'artifact-file' {'artifact_file'}
        'artifact-footer' {'artifact_footer'}
        'artifact-json' {'artifact_json'}
        'artifact-kind' {'artifact_kind'}
        'artifact-link' {'artifact_link'}
        'artifact-manifest-path' {'artifact_manifest_path'}
        'artifact-missing' {'artifact_missing'}
        'artifact-mz' {'artifact_mz'}
        'artifact-mz-read-io' {'artifact_mz_read_io'}
        'artifact-native' {'artifact_native'}
        'artifact-path-noncanonical' {'artifact_path_noncanonical'}
        'artifact-path-prefix-shape' {'artifact_path_prefix_shape'}
        'artifact-path-component-shape' {'artifact_path_component_shape'}
        'artifact-path-other-spelling' {'artifact_path_other_spelling'}
        'artifact-path-normalize-io' {'artifact_path_normalize_io'}
        'artifact-pe-header-io' {'artifact_pe_header_io'}
        'artifact-pe-machine' {'artifact_pe_machine'}
        'artifact-pe-machine-io' {'artifact_pe_machine_io'}
        'artifact-pe-offset' {'artifact_pe_offset'}
        'artifact-pe-offset-io' {'artifact_pe_offset_io'}
        'artifact-pe-open-io' {'artifact_pe_open_io'}
        'artifact-pe-signature' {'artifact_pe_signature'}
        'artifact-root-escape' {'artifact_root_escape'}
        'artifact-source-path' {'artifact_source_path'}
        'artifact-stat-io' {'artifact_stat_io'}
        'artifact-target-kind' {'artifact_target_kind'}
        'artifact-torn' {'artifact_torn'}
        'artifact-trailing' {'artifact_trailing'}
        default {'artifact_unclassified'}
      }
      Phase 92 out $tag
      throw
   }
   Phase 92 out returned
   Phase 93 in entered
   try {$HarnessHash=(Get-FileHash -LiteralPath $Harness -Algorithm SHA256).Hash.ToLowerInvariant()} catch {
      Phase 93 out hash_io
      throw
   }
   Phase 93 out returned
   Phase 90 out returned
 } else {
   if(!$LocalControl){throw 'unbound-harness'}
   Phase 10 out returned
 }
 Assert-Image
 $list=Invoke-Child 20 (@($selectors)+@('--list','--format','terse'))
 Phase 30 in entered
 if($list.exit -ne 0){throw 'list-exit'}
 $names=Read-Names $list.stdout
 Assert-Image
 Phase 30 out returned
 Phase 40 in entered
 $log=[IO.Path]::Combine($Scratch,'harness.log')
 # Keep read handle open without Delete sharing; the harness can truncate/write the already-owned file.
 $guard=[IO.File]::Open($log,[IO.FileMode]::CreateNew,[IO.FileAccess]::ReadWrite,[IO.FileShare]::ReadWrite)
 try {
   Phase 40 out returned
   $test=Invoke-Child 50 (@($selectors)+@('--logfile',$log))
   Phase 60 in entered
   Assert-Image
   if($guard.Length -eq 0 -or $guard.Length -gt 524288){throw 'log-size'}
   $reader=[IO.StreamReader]::new($guard,[Text.UTF8Encoding]::new($false,$true),$false,4096,$true)
   try {$rows=$reader.ReadToEnd()}finally{$reader.Dispose()}
   if(!$rows.EndsWith("`n")){throw 'log-torn'}
   $observed=[Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
   $failed=[Collections.Generic.List[string]]::new()
   $ok=0;$ignored=0
   foreach($row in ($rows.TrimEnd("`n") -split '\r?\n')){
      if($row -cnotmatch '^(?<kind>ok|failed|ignored) (?<name>[A-Za-z0-9_][A-Za-z0-9_:]{0,511})$' -or
         !$names.Contains($Matches.name) -or !$observed.Add($Matches.name)){throw 'log-row'}
      switch -CaseSensitive ($Matches.kind){ok{$ok++};ignored{$ignored++};failed{$failed.Add($Matches.name)}}
   }
   $end=[regex]::Match($test.stdout,'(?m)^test result: (?<kind>ok|FAILED)\. (?<ok>[0-9]+) passed; (?<bad>[0-9]+) failed; (?<ignored>[0-9]+) ignored; [0-9]+ measured; [0-9]+ filtered out; finished in [0-9.]+s\s*\z')
   if(!$end.Success -or !$observed.SetEquals($names) -or [int]$end.Groups['ok'].Value -ne $ok -or
      [int]$end.Groups['bad'].Value -ne $failed.Count -or [int]$end.Groups['ignored'].Value -ne $ignored -or
      (($failed.Count -gt 0) -and ($test.exit -ne 101 -or $end.Groups['kind'].Value -cne 'FAILED')) -or
      (($failed.Count -eq 0) -and ($test.exit -ne 0 -or $end.Groups['kind'].Value -cne 'ok'))){throw 'result-fence'}
   Phase 60 out returned
   $verdict=@{state='observed';exit=$test.exit;selected=$names.Count;failed=$failed.Count;cases=$failed.ToArray()}
 } finally {
   Phase 70 in entered
   $guard.Dispose()
   Phase 70 out returned
 }
} catch {
 $verdict=@{state='unknown';open=$open.ToArray()}
}
return $verdict