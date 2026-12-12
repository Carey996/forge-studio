"""Build a per-machine x64 MSI from exactly the files in the portable ZIP."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import uuid
import xml.etree.ElementTree as xml
import zipfile

# Keep this namespace and each installed path stable across major upgrades.
UPGRADE = uuid.UUID("6f79a592-f8ce-43b2-838c-9c81eb56756c")


def build_msi(archive, version, icon):
    wix = xml.Element("Wix", xmlns="http://schemas.microsoft.com/wix/2006/wi")
    add = xml.SubElement
    product = add(wix, "Product", Id=str(uuid.uuid5(UPGRADE, version)),
                  Name="叙炉", Manufacturer="Forge Studio", Version=version,
                  UpgradeCode=str(UPGRADE).upper(), Language="2052", Codepage="936")
    add(product, "Package", InstallerVersion="500", Compressed="yes", InstallScope="perMachine")
    add(product, "MajorUpgrade", DowngradeErrorMessage="已安装更高版本的叙炉。")
    add(product, "Media", Id="1", Cabinet="studio.cab", EmbedCab="yes")
    add(product, "Icon", Id="AppIcon.ico", SourceFile="AppIcon.ico")
    add(product, "Property", Id="ARPPRODUCTICON", Value="AppIcon.ico")
    target = add(product, "Directory", Id="TARGETDIR", Name="SourceDir")
    add(target, "Directory", Id="ProgramMenuFolder")
    programs = add(target, "Directory", Id="ProgramFiles64Folder")
    install = add(programs, "Directory", Id="INSTALLDIR", Name="Forge Studio")
    feature = add(product, "Feature", Id="Studio", Title="叙炉", Level="1")

    def populate(folder, directory):
        for path in sorted(folder.iterdir()):
            relative = path.relative_to(payload).as_posix()
            guid = uuid.uuid5(UPGRADE, relative)
            key = guid.hex
            if path.is_dir():
                populate(path, add(directory, "Directory", Id="D" + key, Name=path.name))
                continue
            component = add(directory, "Component", Id="C" + key, Guid=str(guid), Win64="yes")
            add(component, "File", Id="F" + key, Name=path.name,
                Source=path.relative_to(stage).as_posix(), KeyPath="yes")
            if relative == "forge-studio.exe":
                # A non-advertised shortcut inherits the executable's embedded icon.
                add(component, "Shortcut", Id="StartMenu", Directory="ProgramMenuFolder",
                    Name="叙炉", Target="[#F" + key + "]", WorkingDirectory="INSTALLDIR")
            add(feature, "ComponentRef", Id="C" + key)

    with tempfile.TemporaryDirectory(dir=archive.parent) as tmp:
        stage = Path(tmp)
        with zipfile.ZipFile(archive) as bundle:
            bundle.extractall(stage)
        payload = stage / archive.stem
        populate(payload, install)
        shutil.copyfile(icon, stage / "AppIcon.ico")
        xml.ElementTree(wix).write(stage / "bundle.wxs", encoding="utf-8", xml_declaration=True)
        subprocess.run(["wixl", "-a", "x64", "-o", "studio.msi", "bundle.wxs"],
                       check=True, cwd=stage)
        # wixl 0.106 emits a neutral string pool and US template even with
        # Product/@Codepage. Set GBK before writing the localized table values.
        (stage / "cp.idt").write_bytes(b"\r\n\r\n936\t_ForceCodepage\r\n")
        def update(*args):
            subprocess.run(["msibuild", "studio.msi", *args], cwd=stage, check=True)

        update("-i", "cp.idt")
        update("-s", "Forge Studio", "Forge Studio", "x64;2052")
        update("-q", "UPDATE Property SET Value = '叙炉' WHERE Property = 'ProductName'",
               "-q", "UPDATE Shortcut SET Name = '叙炉' WHERE Shortcut = 'StartMenu'",
               "-q", "UPDATE Feature SET Title = '叙炉' WHERE Feature = 'Studio'",
               "-q", "UPDATE LaunchCondition SET Description = '已安装更高版本的叙炉。' "
                     "WHERE Condition = 'NOT WIX_DOWNGRADE_DETECTED'")
        for table, expected in (("Property", "ProductName\t叙炉"),
                                ("Shortcut", "StartMenu\tProgramMenuFolder\t叙炉")):
            rows = subprocess.check_output(["msiinfo", "export", "studio.msi", table], cwd=stage)
            if expected.encode() not in rows:
                raise ValueError(f"Missing Chinese name in {table}")
        destination = archive.with_suffix(".msi")
        (stage / "studio.msi").replace(destination)
        print(destination)
