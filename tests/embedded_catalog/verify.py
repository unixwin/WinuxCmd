"""python verify.py CONTROL EMBEDDED DEV   (same architecture, build options and dependencies)"""
import os, shutil, subprocess, sys, tempfile
from pathlib import Path

control, embedded = map(Path,sys.argv[1:3])
dev=Path(sys.argv[3])
english=b'Windows Compatible Linux Command Set'
marker=b'DEV-SUBTITLE'
hint=b'wpm install winuxcmd-i18n-zh-cn'
print('bytes control embedded delta',control.stat().st_size,embedded.stat().st_size,
      embedded.stat().st_size-control.stat().st_size)
with tempfile.TemporaryDirectory() as tmp:
    root=Path(tmp)
    folder=root/'usr/bin'
    folder.mkdir(parents=True)
    ext=root/'.wpm/i18n/zh-CN/catalog.json'
    def run(src,lang='zh-CN',override=False,args=(),rc=1):
        exe=folder/'winuxcmd.exe'
        shutil.copyfile(src,exe)
        cmd=[str(exe),*args]
        env=dict(os.environ,WINUX_LANG=lang,LC_ALL='',LC_MESSAGES='',LANG='C',PYTHONIOENCODING='utf-8')
        env.pop('WINUX_I18N_DEV_FILE',None)
        if override:
            env['WINUX_I18N_DEV_FILE']=str(ext)
        p=subprocess.run(cmd,cwd=root,env=env,capture_output=True,timeout=15)
        print(src.parent.parent.parent.name,lang,override,args,p.returncode,p.stdout.decode('utf8').splitlines()[:2])
        if p.returncode!=rc or p.stderr:
            raise RuntimeError((p.returncode,p.stderr))
        return p.stdout
    def check(ok,msg):
        if not ok:
            raise RuntimeError(msg)
    check(english in run(control),'control fallback')
    zh=run(embedded)
    check('Windows 兼容的 Linux 命令集'.encode() in zh.splitlines()[0] and '用法：'.encode() in zh.splitlines()[1], 'exact snapshot text')
    check(any('\u4e00'<=c<='\u9fff' for c in zh.decode('utf8').splitlines()[0]) and hint not in zh,'embedded help')
    for lang in ('','C','off','zz-ZZ'):
        check(english in run(embedded,lang),'English fallback '+lang)
    ext.parent.mkdir(parents=True)
    ext.write_text('{"messages":{"main.subtitle":"DEV-SUBTITLE"}}',encoding='utf8')
    check(run(embedded)==zh,'implicit external override')
    check(run(embedded,override=True)==zh,'release must ignore dev env')
    check(marker in run(control),'unchanged external lookup')
    dev_base=run(dev)
    check(dev_base.splitlines()[:2]==zh.splitlines()[:2],'implicit dev override')
    changed=run(dev,override=True)
    check(marker in changed.splitlines()[0] and changed.splitlines()[1]==zh.splitlines()[1],'dev precedence or usage fallback')
    ext.rename(ext.with_suffix('.bak'))
    check(run(embedded)==zh and run(dev,override=True)==dev_base,'removed file')

    # Applet help goes through cmd_meta, separately from the top-level help.
    def ls_help(src, override=False):
        return run(src, override=override, args=('ls', '--help'), rc=0)

    clean = ls_help(embedded)
    description = '列出有关 FILE 的信息'.encode()
    check('用法：'.encode() in clean and description in clean, 'embedded ls help')
    ext.write_text('{"messages":{"common.usage":"DEV-USAGE"}}', encoding='utf8')
    check(ls_help(embedded) == clean, 'external catalog changed ls help')
    changed = ls_help(dev, override=True)
    check(b'DEV-USAGE' in changed and description in changed, 'ls help per-key fallback')
    ext.rename(ext.with_suffix('.saved'))
    check(ls_help(embedded) == clean, 'ls help changed after removing catalog')

    if embedded.suffix.lower()=='.exe':
        for lang in ('C','zh-CN'):
            check(run(embedded,lang,args=('echo','sample'),rc=0).strip()==b'sample','data changed')
    import io,zipfile
    def packed(src):
        buf=io.BytesIO()
        with zipfile.ZipFile(buf,'w') as z:
            z.writestr(zipfile.ZipInfo('winuxcmd.exe'),src.read_bytes(),zipfile.ZIP_DEFLATED)
        return len(buf.getvalue())
    a,b=packed(control),packed(embedded)
    print('single-exe zip (not release bundle)',a,b,b-a)
    print('PASS',embedded.suffix)
