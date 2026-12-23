"""Build the independent NekoBox Qt front end for Windows x64, with no release publishing."""
from pathlib import Path
import hashlib, os, shutil, subprocess as sp, sys, time, zipfile

KIT = Path(__file__).resolve().parent
WORK = Path.cwd().resolve()
SRC = WORK/'upstream'
PREFIX = WORK/'deps'
OUT = WORK/'portable'
GUI = 'NekoBox-VLESS-Chrome.exe'
UPSTREAM = 'adef6cd4af7dffc77235c524086f3dc4100d8457'
RUNTIME_SHA = 'a492224792c38bd1a3b7a5438b1431c5cb4260f55e9a121db3b2ce1603f7664a'
QT_FILE = 'Qt6.7.2-Windows-x86_64-VS2022-17.10.3-20240621.7z'
LIBS = [
    ('zxing-cpp/zxing-cpp', 'bdb857efae30f5f2abfcf3d626bf1156dc055bae', ['-DBUILD_EXAMPLES=OFF','-DBUILD_BLACKBOX_TESTS=OFF','-DBUILD_UNIT_TESTS=OFF']),
    ('jbeder/yaml-cpp', '0579ae3d976091d7d664aa9d2527e0d0cff25763', ['-DYAML_CPP_BUILD_TESTS=OFF','-DYAML_CPP_BUILD_TOOLS=OFF','-DBUILD_TESTING=OFF']),
    ('protocolbuffers/protobuf', 'c9869dc7803eb0a21d7e589c40ff4f9288cd34ae', ['-Dprotobuf_BUILD_TESTS=OFF','-Dprotobuf_MSVC_STATIC_RUNTIME=OFF','-Dprotobuf_WITH_ZLIB=OFF']),
]
def run(*cmd, cwd=WORK):
    print('+', *cmd, flush=True)
    sp.run(list(map(str,cmd)), cwd=cwd, check=True)

def sha(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f,'sha256').hexdigest()

def download(url, dest):
    run('curl.exe','--fail','--silent','--show-error','--location','--retry','4',
        '--proto','=https','--proto-redir','=https',url,'--output',dest)
    print(dest, sha(dest), flush=True)

def fetch(repo, commit, dest):
    dest.mkdir(parents=True,exist_ok=True)
    run('git','init','-q',cwd=dest)
    run('git','fetch','--no-tags','--depth=1','https://github.com/'+repo+'.git',commit,cwd=dest)
    run('git','-c','core.autocrlf=false','checkout','--detach',commit,cwd=dest)

def prepare():
    fetch('MatsuriDayo/nekoray', UPSTREAM, SRC)
    run('git','-c','core.autocrlf=false','submodule','update','--init','--recursive',cwd=SRC)
    run(sys.executable,KIT/'check-patch.py',SRC)
    run('git','-c','core.autocrlf=false','apply','--whitespace=error',KIT/'neko-vless-chrome.patch',cwd=SRC)
    # Label this build distinctly in Windows and the UI.
    for rel, old, new in [
        ('cmake/windows/windows.cmake','FILE_DESCRIPTION "nekobox"','FILE_DESCRIPTION "NekoBox VLESS Chrome (unofficial)"'),
        ('ui/mainwindow.cpp','setWindowTitle(make_title(false));',
         'setWindowTitle(make_title(false) + QStringLiteral(" | VLESS Chrome (unofficial)"));')]:
        p=SRC/rel
        data=p.read_bytes()
        if data.count(old.encode()) != 1: raise RuntimeError(rel)
        p.write_bytes(data.replace(old.encode(),new.encode()))
    download('https://github.com/MatsuriDayo/nekoray/releases/download/4.0.1/nekoray-4.0.1-2024-12-12-windows64.zip', WORK/'release.zip')
    if sha(WORK/'release.zip') != RUNTIME_SHA: raise RuntimeError('WinGet SHA256 mismatch')
    with zipfile.ZipFile(WORK/'release.zip') as archive: archive.extractall(WORK/'runtime')
    download('https://github.com/MatsuriDayo/nekoray_qt_runtime/releases/download/20220503/'+QT_FILE,WORK/'qt.7z')
    run('7z','x','-y','-oqtsdk','qt.7z')

def build_deps():
    for repo, commit, switches in LIBS:
        src=WORK/'thirdparty'/repo.split('/')[-1]
        fetch(repo,commit,src)
        build=src/'build-win'
        run('cmake','-S',src,'-B',build,'-GNinja','-DCMAKE_BUILD_TYPE=Release',
            '-DCMAKE_INSTALL_PREFIX='+PREFIX.as_posix(),'-DBUILD_SHARED_LIBS=OFF',*switches)
        run('cmake','--build',build,'--target','install','--parallel','4')

def build():
    qt=next((WORK/'qtsdk').rglob('Qt6Config.cmake')).parents[3]
    os.environ['PATH']=str(qt/'bin')+os.pathsep+str(PREFIX/'bin')+os.pathsep+os.environ['PATH']
    run('cmake','-S',SRC,'-B',WORK/'build','-GNinja','-DQT_VERSION_MAJOR=6',
        '-DCMAKE_BUILD_TYPE=Release','-DCMAKE_PREFIX_PATH='+qt.as_posix()+';'+PREFIX.as_posix(),
        '-DQt6_DIR='+(qt/'lib/cmake/Qt6').as_posix(),'-DNKR_LIBS='+PREFIX.as_posix())
    run('cmake','--build',WORK/'build','--target','nekobox','--parallel','3')

def package():
    shutil.copytree(WORK/'runtime/nekoray',OUT)
    (OUT/'nekobox.exe').unlink()
    shutil.copy2(WORK/'build/nekobox.exe',OUT/GUI)
    crt=next((Path(os.environ['VCToolsRedistDir'])/'x64').glob('Microsoft.VC*.CRT'))
    for dll in crt.glob('*.dll'): shutil.copy2(dll,OUT/dll.name)
    for name in ('COPYING','README.txt','Chrome-RU.txt'): shutil.copy2(KIT/name, OUT/name)
    shutil.copytree(KIT/'NekoBox-Chrome',OUT/'NekoBox-Chrome')
    for name in (GUI,'nekobox_core.exe','Qt6Core.dll','platforms/qwindows.dll','msvcp140.dll','vcruntime140.dll'):
        if not (OUT/name).is_file(): raise RuntimeError('Missing '+name)
    if 'VLESS Chrome'.encode('utf-16le') not in (OUT/GUI).read_bytes(): raise RuntimeError('Missing tab')
    source=OUT/'source'
    source.mkdir()
    with zipfile.ZipFile(source/'nekobox-ui-source.zip','w',zipfile.ZIP_DEFLATED) as z:
        for folder in (SRC,KIT):
            for f in folder.rglob('*'):
                if not f.is_file() or '.git' in f.parts or '__pycache__' in f.parts: continue
                z.write(f,f.relative_to(folder.parent))
    with (OUT/'SHA256SUMS.txt').open('w',encoding='utf-8') as fp:
        for f in sorted(OUT.rglob('*')):
            if f.is_file() and f.name!='SHA256SUMS.txt':
                print(sha(f)+'  '+f.relative_to(OUT).as_posix(),file=fp)
    print('GUI SHA-256:',sha(OUT/GUI))

if __name__=='__main__':
    for step in sys.argv[1:] or ['prepare','deps','build','package']:
        {'prepare':prepare,'deps':build_deps,'build':build,'package':package}[step]()
