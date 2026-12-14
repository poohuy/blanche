<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs">
  <Package Name="Blanche"
           Manufacturer="Blanche Maintainers"
           UpgradeCode="32c491b3-1770-5876-a2b5-b3c4847bb378"
           Language="1033"
           Codepage="1252"
           Version="0.1.0"
           InstallerVersion="200">
    <SummaryInformation Keywords="Installer"
                        Description="Blanche Installer"
                        Manufacturer="Blanche Maintainers"/>
    <MajorUpgrade DowngradeErrorMessage="A newer version of Blanche is already installed."/>
    <Media Id="1"
           Cabinet="Blanche.cab"
           EmbedCab="yes"/>
    <StandardDirectory Id="ProgramFiles64Folder">
      <Directory Id="Blanche" Name="Blanche">
        <Directory Id="INSTALLDIR" Name="Blanche">
            <Component Id="Blanche"
                       Guid="71e8c158-3781-5e02-9104-2947f39c4787"
                       Bitness="always64">
              <File Id="BlancheEXE"
                    Name="blanche.exe"
                    DiskId="1"
                    Source="${windowize(exe_path)}\blanche.exe"
                    KeyPath="yes">
              </File>
	            ${include_dependencies()}
            </Component>

            ${include_directory(resources_path, "resources")}
          </Directory>
        </Directory>
      </StandardDirectory>

      <StandardDirectory Id="ProgramMenuFolder">
        <Directory Id="ProgramMenuDir" Name="Blanche">
          <Component Id="ProgramMenuDir" Guid="3580ca86-dc7a-5adf-a95d-aa86eac33d81">
            <RemoveFolder Id="ProgramMenuDir" On="both"/>
            <RegistryValue Root="HKCU"
                           Key="Software\Blanche\Blanche"
                           Type="string"
                           Value=""
                           KeyPath="yes"/>
            <Shortcut Id="StartMenuBlanche"
              Directory="ProgramMenuDir"
              Name="Blanche"
              Target="[INSTALLDIR]blanche.exe"
              WorkingDirectory="INSTALLDIR"
              Icon="blanche.exe"/>
          </Component>
        </Directory>
      </StandardDirectory>

      <Feature Id="Complete" Level="1">
        <ComponentRef Id="Blanche"/>
         % for c in components:
         <ComponentRef Id="${c}"/>
         % endfor
        <ComponentRef Id="ProgramMenuDir"/>
      </Feature>

      <Icon Id="blanche.exe" SourceFile="${windowize(exe_path)}\blanche.exe"/>
    </Package>
</Wix>
<%!
import os
import os.path as path
import re
import uuid

def make_id(s):
    s = s.replace("-", "_").replace("/", "_").replace("\\", "_")
    return "Id{}".format(s)

def listfiles(directory):
    return [f for f in os.listdir(directory)
            if path.isfile(path.join(directory, f))]

def listdirs(directory):
    return [f for f in os.listdir(directory)
            if path.isdir(path.join(directory, f))]

def listdeps(temp_dir):
    return [path.join(temp_dir, f) for f in os.listdir(temp_dir) if os.path.isfile(path.join(temp_dir, f)) and f != "blanche.exe"]

def windowize(p):
    if not p.startswith("/"):
        return p
    return re.sub("^/([^/])+", "\\1:", p)

components = []
%>

<%def name="include_dependencies()">
% for f in listdeps(dir_to_temp):
              <File Id="${make_id(path.basename(f)).replace(".","").replace("+","x")}"
                    Name="${path.basename(f)}"
                    Source="${f}"
                    DiskId="1"/>
% endfor
</%def>

<%def name="include_directory(d, n)">
<Directory Id="${make_id(path.basename(d))}" Name="${n}">
  <Component Id="${make_id(path.basename(d))}"
             Guid="${uuid.uuid4()}"
             Bitness="always64">
    <CreateFolder/>
    <% components.append(make_id(path.basename(d))) %>
    % for f in listfiles(d):
    <File Id="${make_id(path.join(d, f).replace(dir_to_temp, ""))}"
          Name="${f}"
          Source="${windowize(path.join(d, f))}"
          DiskId="1"/>
    % endfor
  </Component>

  % for f in listdirs(d):
  ${include_directory(path.join(d, f), f)}
  % endfor
</Directory>
</%def>
