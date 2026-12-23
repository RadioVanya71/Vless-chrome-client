"""Run against the unmodified 4.0.1 source tree. No writes to that tree."""
from pathlib import Path
import tempfile, shutil, subprocess, sys
import xml.etree.ElementTree as ET
import re
root = Path(sys.argv[1])
patch = Path(__file__).resolve().with_name('neko-vless-chrome.patch')
with tempfile.TemporaryDirectory() as work:
    dest = Path(work) / 'ui'
    dest.mkdir()
    for name in ['mainwindow.cpp', 'mainwindow.h', 'mainwindow.ui']:
        shutil.copyfile(root/'ui'/name, dest/name)
    def apply(*flags):
        subprocess.run(['git', '-c', 'core.autocrlf=false', 'apply', '--whitespace=error', *flags, str(patch)], check=True, cwd=work)
    apply('--check')
    apply()
    src = (dest / 'mainwindow.cpp').read_text(encoding='utf-8')
    hdr = (dest / 'mainwindow.h').read_text(encoding='utf-8')
    page = src.split('void MainWindow::setupChromePage() {')[1].split('void MainWindow::on_tabWidget_currentChanged')[0]
    form = ET.parse(dest / 'mainwindow.ui')
    names = {node.get('name') for node in form.iter()}
    assert set(re.findall(r'ui->(\w+)', page)) <= names
    assert len(form.findall(".//widget[@name='proxyListTable']/column")) == 5
    assert form.find(".//layout[@name='verticalLayout_3']/item/widget[@name='splitter']") is not None
    assert 'ui->tabWidget->addTab(' not in page
    assert 'table->setModel(ui->proxyListTable->model())' in page
    assert 'table->setSelectionModel(ui->proxyListTable->selectionModel())' in page
    for signal in ('chromeGroupsChanged', 'chromeStatusChanged'):
        assert f'void {signal}();' in hdr and f'emit {signal}();' in src and f'&MainWindow::{signal}' in page
    for name in ('neko_start', 'neko_stop', 'on_menu_update_subscription_triggered', 'speedtest_current_group'):
        assert name + '(' in page and name + '(' in hdr
    apply('--reverse')
    for f in dest.iterdir():
        assert f.read_bytes() == (root / 'ui' / f.name).read_bytes()
print("Patch applies and reverses. UI object names, model sharing, signals and action references checked.")
