$owner = [Security.Principal.WindowsIdentity]::GetCurrent().User
$administrators = [Security.Principal.SecurityIdentifier]::new('S-1-5-32-544')
$system = [Security.Principal.SecurityIdentifier]::new('S-1-5-18')
$allowed = @($owner.Value, $administrators.Value, $system.Value)

function Assert-PrivateAcl([string]$Path, [switch]$RequireProtected) {
    $item = Get-Item -LiteralPath $Path -Force
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw 'Migrasi menolak reparse point pada folder atau database tujuan.'
    }
    $acl = Get-Acl -LiteralPath $Path
    if ($RequireProtected -and !$acl.AreAccessRulesProtected) {
        throw 'Folder database masih mewarisi ACL proyek.'
    }
    $rules = $acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier])
    foreach ($rule in $rules) {
        if ($rule.AccessControlType -eq 'Allow' -and $rule.IdentityReference.Value -notin $allowed) {
            throw 'ACL database mengizinkan akun di luar daftar yang disetujui.'
        }
    }
}

function Initialize-PrivateFolder([string]$Path) {
    if (!(Test-Path -LiteralPath $Path)) {
        $acl = [Security.AccessControl.DirectorySecurity]::new()
        $acl.SetOwner($owner)
        $acl.SetAccessRuleProtection($true, $false)
        $inherit = [Security.AccessControl.InheritanceFlags]::ContainerInherit -bor
            [Security.AccessControl.InheritanceFlags]::ObjectInherit
        foreach ($sid in @($owner, $administrators, $system)) {
            $rule = [Security.AccessControl.FileSystemAccessRule]::new(
                $sid, 'FullControl', $inherit, 'None', 'Allow'
            )
            $acl.AddAccessRule($rule)
        }
        $null = [IO.Directory]::CreateDirectory($Path, $acl)
    }
    Assert-PrivateAcl -Path $Path -RequireProtected
}

