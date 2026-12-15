# Privacy

Pixtack doesn't collect, store or send any personal data. The only time it connects
to the internet is the optional update check below.

- Screenshots stay on your PC. They only go where you put them: the clipboard, a file
  you save, or a pin on your screen.
- Copy text (OCR) uses Windows' built-in text recognition, which runs on your PC.
- Pixtack keeps its settings and an error log in `%APPDATA%\Pixtack`. They never leave
  your PC; you can send the log yourself when reporting a problem. Deleting the folder
  removes them.
- **Update check:** while **Tell me when a new version is out** is on (Settings, or the
  welcome window on the first start), Pixtack opens
  `https://github.com/FakhrulNazmi/pixtack/releases/latest` once a day to see the
  newest version number. Only the page's headers are read. The request says only which
  Pixtack version is asking ("Pixtack/1.3.3"); nothing about you, your PC or your
  screenshots is sent. Like any website, GitHub sees the request and your IP
  address ([GitHub's privacy statement](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement)).
  Turn the switch off and Pixtack never connects to the internet.
- If **Start with Windows** is on (the default), Pixtack adds one entry under
  `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run`; turning it off
  removes it.

Questions: open an [issue](https://github.com/FakhrulNazmi/pixtack/issues).
