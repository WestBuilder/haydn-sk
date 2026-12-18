//! Scan local, already unlocked data only. No external commands or network.
use std::{fs, path::{Path,PathBuf}, io::Read};
use skyward_ui::{app::LibraryItem,avatar::Avatar};
fn regular(path:&Path, max:u64) -> Option<Vec<u8>> {
    let m=path.symlink_metadata().ok()?;
    if !m.is_file() || m.len()>max {return None}
    let mut data=Vec::new();fs::File::open(path).ok()?.take(max+1).read_to_end(&mut data).ok()?;
    (data.len() as u64<=max).then_some(data)
}
pub fn profile(px:u32) -> (Option<String>,Option<Avatar>) {
    let name=["settings_global.xml","settings_secure.xml"].iter().find_map(|p| {
        let b=regular(&Path::new("/data/system/users/0").join(p),4<<20)?;
        skyward_ui::avatar::name_from_settings(&b)
    });
    let standard=Path::new("/data/system/users/0/photo.png");
    let avatar=Avatar::read(standard,px).ok().or_else(|| {
        let dir=Path::new("/data/data/com.xiaomi.account/files");
        fs::read_dir(dir).ok()?.flatten().filter(|e|e.file_name().to_string_lossy().starts_with("xiaomi_user_avatar_")).take(4).find_map(|e|Avatar::read(&e.path(),px).ok())
    });
    (name,avatar)
}
fn dirs(path:&Path) -> std::io::Result<Vec<PathBuf>> {
    let mut dirs=Vec::new();
    for e in fs::read_dir(path)?.take(4096) {
        let e=e?; if e.file_type()?.is_dir() { dirs.push(e.path()); }
    }
    Ok(dirs)
}
pub fn collect(modules:bool) -> Result<Vec<LibraryItem>,String> {
    if !skyward_crypto::data::mounted_already() {return Err("请先解密并挂载 data".into())}
    let root=if modules {"/data/adb/modules"} else {"/data/app"};
    let mut rows=Vec::new();
    let folders=match dirs(Path::new(root)) {
        Ok(v)=>v, Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(rows),Err(e)=>return Err(e.to_string()),
    };
    for p in folders {
        if modules {
            let Some(bytes)=regular(&p.join("module.prop"),64<<10) else {continue};
            let prop=String::from_utf8_lossy(&bytes);
            let field=|key:&str|prop.lines().find_map(|l|l.strip_prefix(key)).map(str::trim).filter(|s|!s.is_empty());
            let name=field("name=").unwrap_or_else(||p.file_name().and_then(|s|s.to_str()).unwrap_or("Module"));
            let status=if p.join("remove").exists(){"待移除"}else if p.join("disable").exists(){"已停用"}else{"已启用"};
            let version:String=field("version=").unwrap_or("").chars().take(24).collect();
            rows.push(LibraryItem{label:name.chars().take(64).collect(),path:p.display().to_string(),detail:format!("{status}  {version}")});
        } else {
            let app_dirs=if p.join("base.apk").is_file(){vec![p]}else{dirs(&p).unwrap_or_default()};
            for folder in app_dirs {
                let Ok(m)=folder.join("base.apk").symlink_metadata() else{continue};
                if !m.is_file(){continue}
                let Some(id)=folder.file_name().and_then(|n|n.to_str()).and_then(|n|n.split('-').next()) else {continue};
                let size=m.len() as f64/(1<<20) as f64;
                rows.push(LibraryItem{label:id.chars().take(128).collect(),path:folder.display().to_string(),detail:format!("base.apk  ·  {size:.1} MiB")});
            }
        }
        if rows.len()>=4096 {break}
    }
    rows.sort_by_cached_key(|a|a.label.to_lowercase());
    Ok(rows)
}
