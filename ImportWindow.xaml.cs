using System.ComponentModel;
using System.Windows;
using System.Windows.Data;

namespace TrayLauncher;

public partial class ImportWindow : Window
{
    private readonly LauncherConfig _cfg;
    private readonly List<ImportCandidate> _candidates;

    public ImportWindow(LauncherConfig cfg)
    {
        _cfg = cfg;
        InitializeComponent();
        var existing = cfg.Groups.SelectMany(g => g.Items).Select(i => i.SourceId).OfType<string>().ToHashSet();
        _candidates = StreamDeckImporter.Scan(existing);
        ((CollectionViewSource)Resources["Grouped"]).Source = _candidates;
        foreach (var c in _candidates) c.PropertyChanged += (_, _) => UpdateCount();

        int runnable = _candidates.Count(c => c.CanImport);
        Summary.Text = _candidates.Count == 0
            ? "No Stream Deck profiles found in %APPDATA%\\Elgato\\StreamDeck."
            : $"Found {_candidates.Count} buttons. {runnable} can run without Stream Deck (open, website, text, hotkey, media, Advanced Launcher, Super Macro, volume, Zoom). The rest are plugin actions and are greyed out.";
        UpdateCount();
    }

    private void UpdateCount()
    {
        int n = _candidates.Count(c => c.Selected);
        ImportButton.Content = n == 0 ? "Import" : $"Import {n}";
    }

    private void SelectAll_Click(object sender, RoutedEventArgs e)
    {
        foreach (var c in _candidates) c.Selected = c.CanImport && !c.AlreadyImported;
    }

    private void SelectNone_Click(object sender, RoutedEventArgs e)
    {
        foreach (var c in _candidates) c.Selected = false;
    }

    private void Import_Click(object sender, RoutedEventArgs e)
    {
        var picked = _candidates.Where(c => c.Selected && c.Item != null).ToList();
        if (picked.Count == 0) { DialogResult = false; return; }
        foreach (var c in picked)
        {
            string groupName = OneGroupBox.IsChecked == true ? "Stream Deck" : c.Group;
            var group = _cfg.Groups.FirstOrDefault(g => !g.IsPinned && g.Name == groupName);
            if (group == null)
            {
                group = new LauncherGroup { Name = groupName };
                _cfg.Groups.Add(group);
            }
            var item = c.Item!;
            // The deck's own key image wins over the shell icon, so the tile looks like the button.
            item.Icon = StreamDeckImporter.CopyIcon(c.ImagePath, item.Id);
            group.Items.Add(item);
        }
        DialogResult = true;
    }
}
