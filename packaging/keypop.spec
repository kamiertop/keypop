Name:           keypop
Version:        0.2.2
Release:        1%{?dist}
Summary:        On-screen keystroke display for GNOME Wayland
License:        MIT
URL:            https://github.com/kamiertop/keypop

Requires:       libxkbcommon
Requires:       xkeyboard-config
Requires:       hicolor-icon-theme
Recommends:     gnome-shell-extension-appindicator

%description
Keypop is a lightweight on-screen keystroke display for Fedora GNOME (Wayland),
built for screencasts, tutorials, and live demos. It includes the keypop-gui
control panel / AppIndicator tray app and the matching GNOME Shell extension.

%install
rm -rf %{buildroot}
install -Dm755 "%{sourcedir}/keypop-gui" \
    "%{buildroot}%{_bindir}/keypop-gui"
install -Dm644 "%{sourcedir}/assets/keypop.svg" \
    "%{buildroot}%{_datadir}/icons/hicolor/scalable/apps/keypop.svg"
install -Dm644 "%{sourcedir}/keypop.desktop" \
    "%{buildroot}%{_datadir}/applications/keypop.desktop"
install -Dm644 -t "%{buildroot}%{_datadir}/gnome-shell/extensions/keypop@gmail.com" \
    "%{sourcedir}/extension/metadata.json" \
    "%{sourcedir}/extension/extension.js" \
    "%{sourcedir}/extension/prefs.js"
install -Dm644 "%{sourcedir}/LICENSE" \
    "%{buildroot}%{_licensedir}/%{name}/LICENSE"
install -Dm644 -t "%{buildroot}%{_docdir}/%{name}" \
    "%{sourcedir}/README.md" \
    "%{sourcedir}/README.zh-CN.md" \
    "%{sourcedir}/CHANGELOG.md"

%post
echo "Keypop installed (keyboard read access is preconfigured via setgid input)."
echo "Log out and log back in once, then enable 'Keypop' in GNOME Extensions (keypop@gmail.com)."

%files
%{_licensedir}/%{name}/LICENSE
%{_docdir}/%{name}/
%attr(2755, root, input) %{_bindir}/keypop-gui
%{_datadir}/applications/keypop.desktop
%{_datadir}/icons/hicolor/scalable/apps/keypop.svg
%{_datadir}/gnome-shell/extensions/keypop@gmail.com/

%changelog
* Fri Dec 25 2026 kamiertop - 0.2.0-1
- Initial RPM package for Keypop 0.2.0 with GNOME extension v5
