using System.IO;
using System.Windows;
using System.Windows.Controls;
using Microsoft.Win32;

namespace TrayLauncher;

public partial class ItemEditorWindow : Window
{
    private readonly LauncherConfig _cfg;
    private readonly LauncherItem? _original;
    private readonly LauncherGroup _originalGroup;

    private static readonly Dictionary<ItemKind, string[]> Choices = new()
    {
        [ItemKind.Media] = new[] { "PlayPause", "Next", "Previous", "Stop", "VolumeUp", "VolumeDown", "Mute" },
        [ItemKind.Zoom] = new[] { "Mute", "Video", "Share", "Leave", "Focus" },
    };

    public ItemEditorWindow(LauncherConfig cfg, LauncherItem? item, LauncherGroup group)
    {
        _cfg = cfg;
        _original = item;
        _originalGroup = group;
        InitializeComponent();

        KindBox.ItemsSource = Enum.GetValues<ItemKind>();
        GroupBox.ItemsSource = cfg.Groups;
        GroupBox.SelectedItem = group;

        var src = item ?? new LauncherItem { Kind = ItemKind.App };
        Heading.Text = item == null ? "Add item" : "Edit item";
        Title = Heading.Text;
        NameBox.Text = src.Name;
        KindBox.SelectedItem = src.Kind;
        TargetBox.Text = src.Target;
        ArgsBox.Text = src.Arguments ?? "";
        DirBox.Text = src.WorkingDir ?? "";
        AdminBox.IsChecked = src.RunAsAdmin;
        EnterBox.IsChecked = src.AppendEnter;
        AlternateBox.Text = src.Alternate ?? "";
        IconBox.Text = src.Icon ?? "";
        UpdateFields();
        if (Choices.TryGetValue(src.Kind, out _)) ChoiceBox.SelectedItem = src.Target;
        Loaded += (_, _) => NameBox.Focus();
    }

    private ItemKind Kind => KindBox.SelectedItem is ItemKind k ? k : ItemKind.App;

    private void KindBox_SelectionChanged(object sender, SelectionChangedEventArgs e) => UpdateFields();

    private void UpdateFields()
    {
        if (TargetBox == null) return;
        var k = Kind;
        bool multiline = k is ItemKind.Text or ItemKind.Macro or ItemKind.MacroToggle;
        TargetBox.AcceptsReturn = multiline;
        TargetBox.TextWrapping = multiline ? TextWrapping.Wrap : TextWrapping.NoWrap;
        TargetBox.MinHeight = multiline ? 80 : 0;
        AppPanel.Visibility = k == ItemKind.App ? Visibility.Visible : Visibility.Collapsed;
        BrowseButton.Visibility = k == ItemKind.App ? Visibility.Visible : Visibility.Collapsed;
        EnterBox.Visibility = k == ItemKind.Text ? Visibility.Visible : Visibility.Collapsed;
        AlternatePanel.Visibility = k == ItemKind.MacroToggle ? Visibility.Visible : Visibility.Collapsed;

        bool choice = Choices.TryGetValue(k, out var opts);
        ChoiceBox.Visibility = choice ? Visibility.Visible : Visibility.Collapsed;
        TargetBox.Visibility = choice ? Visibility.Collapsed : Visibility.Visible;
        if (choice)
        {
            ChoiceBox.ItemsSource = opts;
            if (ChoiceBox.SelectedItem == null) ChoiceBox.SelectedIndex = 0;
        }

        (TargetLabel.Text, Hint.Text) = k switch
        {
            ItemKind.App => ("Program, file or folder", "Drag files onto the flyout to add them faster. Bare names like wt.exe are found on PATH."),
            ItemKind.Url => ("Web address", "https:// is added if you leave it off."),
            ItemKind.Hotkey => ("Keys", "Example: Ctrl+Shift+Esc. Separate several presses with ;  (Win+Ctrl+Right; Alt+Tab). Sent to the window you were using."),
            ItemKind.HotkeySwitch => ("Keys (first; second)", "Alternates between the two chords on each press."),
            ItemKind.Text => ("Text to type", "Typed into the window you were using before opening the launcher."),
            ItemKind.Macro or ItemKind.MacroToggle => ("Macro", "Super Macro syntax: {{Ctrl}{c}}  {{Enter}}  {{pause:200}}  plain text. Newlines press Enter."),
            ItemKind.Media => ("Media key", "Sent system-wide, like a keyboard media key."),
            ItemKind.HomeAssistant => ("Home Assistant entity", "An entity id such as switch.office_pc. Click turns it on, or off after asking; the tile's dot shows its state. Signs in with the credential named in Settings (default home-assistant.xml in the data folder)."),
            ItemKind.Zoom => ("Zoom action", "Focuses the Zoom meeting window, then sends Zoom's default shortcut (Alt+A, Alt+V, Alt+S, Alt+Q)."),
            _ => ("Target", ""),
        };
    }

    private void Browse_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFileDialog { Filter = "Programs and shortcuts|*.exe;*.lnk;*.bat;*.cmd;*.ps1|All files|*.*", DereferenceLinks = false };
        if (dlg.ShowDialog(this) != true) return;
        var probe = FlyoutWindow.ItemFromPath(dlg.FileName);
        TargetBox.Text = probe.Target;
        if (string.IsNullOrWhiteSpace(NameBox.Text)) NameBox.Text = probe.Name;
    }

    private void BrowseIcon_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFileDialog { Filter = "Images and icons|*.png;*.ico;*.exe;*.jpg|All files|*.*" };
        if (dlg.ShowDialog(this) == true) IconBox.Text = dlg.FileName;
    }

    private void Save_Click(object sender, RoutedEventArgs e)
    {
        var k = Kind;
        string target = Choices.ContainsKey(k) ? ChoiceBox.SelectedItem as string ?? "" : TargetBox.Text.Trim();
        if (target.Length == 0)
        {
            MessageBox.Show(this, "Fill in the target first.", Title);
            return;
        }
        string name = NameBox.Text.Trim();
        if (name.Length == 0)
            name = k == ItemKind.App ? Path.GetFileNameWithoutExtension(target.Trim('"')) : k == ItemKind.Url ? target : $"{k} {target}";

        var item = _original ?? new LauncherItem();
        item.Name = name;
        item.Kind = k;
        item.Arguments = k == ItemKind.App && ArgsBox.Text.Trim().Length > 0 ? ArgsBox.Text.Trim() : null;
        item.WorkingDir = k == ItemKind.App && DirBox.Text.Trim().Length > 0 ? DirBox.Text.Trim() : null;
        item.RunAsAdmin = k == ItemKind.App && AdminBox.IsChecked == true;
        item.AppendEnter = k == ItemKind.Text && EnterBox.IsChecked == true;
        item.Alternate = k == ItemKind.MacroToggle ? AlternateBox.Text : null;
        item.Icon = IconBox.Text.Trim().Length > 0 ? IconBox.Text.Trim() : null;
        item.Target = target; // last: setting it refreshes the icon
        item.InvalidateImage();

        var group = GroupBox.SelectedItem as LauncherGroup ?? _originalGroup;
        if (_original == null) group.Items.Add(item);
        else if (group != _originalGroup)
        {
            _originalGroup.Items.Remove(item);
            group.Items.Add(item);
        }
        DialogResult = true;
    }
}
