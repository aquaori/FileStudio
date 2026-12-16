param([Parameter(Mandatory=$true)][string]$Source,[Parameter(Mandatory=$true)][string]$Result)
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$form=New-Object Windows.Forms.Form
$form.Text='FileStudio drag fixture'
$form.TopMost=$true
$form.StartPosition='Manual'
$area=[Windows.Forms.Screen]::PrimaryScreen.WorkingArea
$form.Location=New-Object Drawing.Point(($area.Right-335),($area.Top+50))
$form.Size=New-Object Drawing.Size(330,270)
$sourceButton=New-Object Windows.Forms.Button
$sourceButton.Text='drag-source';$sourceButton.AccessibleName='drag-source';$sourceButton.Dock='Top';$sourceButton.Height=90
$sourceButton.add_MouseDown({
    if($_.Button -eq [Windows.Forms.MouseButtons]::Left){
        $data=New-Object Windows.Forms.DataObject
        $files=New-Object Collections.Specialized.StringCollection
        [void]$files.Add($Source);$data.SetFileDropList($files)
        [void]$sourceButton.DoDragDrop($data,[Windows.Forms.DragDropEffects]::Copy)
    }
})
$target=New-Object Windows.Forms.Label
$target.Text='drag-target';$target.AccessibleName='drag-target';$target.Dock='Fill';$target.TextAlign='MiddleCenter';$target.AllowDrop=$true
$target.add_DragEnter({[IO.File]::AppendAllText($Result+'.log','DragEnter allowed='+$_.AllowedEffect+' '+($_.Data.GetFormats() -join ',')+[Environment]::NewLine);if($_.Data.GetDataPresent([Windows.Forms.DataFormats]::FileDrop)){$_.Effect=[Windows.Forms.DragDropEffects]::Copy}})
$target.add_DragOver({if($_.Data.GetDataPresent([Windows.Forms.DataFormats]::FileDrop)){$_.Effect=[Windows.Forms.DragDropEffects]::Copy}})
$target.add_DragLeave({[IO.File]::AppendAllText($Result+'.log','DragLeave'+[Environment]::NewLine)})
$target.add_DragDrop({[IO.File]::AppendAllText($Result+'.log','DragDrop'+"\n");if($_.Data.GetDataPresent([Windows.Forms.DataFormats]::FileDrop)){[IO.File]::WriteAllLines($Result,[string[]]$_.Data.GetData([Windows.Forms.DataFormats]::FileDrop),[Text.UTF8Encoding]::new($false))}})
$form.Controls.Add($target);$form.Controls.Add($sourceButton)
[void]$form.ShowDialog()
